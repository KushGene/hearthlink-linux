//! WoW Forever sync for WowUtils Bridge 1.3.0:
//!
//! - Reads `localData.lootWindows`, `localData.awards` and `localData.presence` from
//!   `WowUtilsDB` in WoW Forever accounts.
//! - Offers and uploads unseen loot windows (`/bridge/v1/forever/loot-windows/offer` and
//!   `/bridge/v1/forever/loot-windows`).
//! - Offers and uploads unseen loot awards and group presence (`/bridge/v1/forever/awards/offer`
//!   and `/bridge/v1/forever/awards`).
//! - Keeps local ledgers (`forever-loot-windows.json` and `forever-awards.json`) so items
//!   already acknowledged or rejected are not sent again, and gives up on an item after
//!   three failed attempts.

use super::{ApiError, API_BASE, Inner};
use crate::core::{self, lua, store};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::PathBuf;

const LEDGER_SCHEMA: i64 = 1;
const MAX_TRIES: u32 = 3;
const RATE_LIMIT_WAIT: i64 = 300;
const SYNC_POLL: i64 = 300;
const WINDOW_BATCH: usize = 500;
const AWARD_BATCH: usize = 500;

pub(super) fn region_code(region: i64) -> Option<&'static str> {
    match region {
        1 => Some("us"),
        2 => Some("kr"),
        3 => Some("eu"),
        4 => Some("tw"),
        _ => None,
    }
}

pub(super) fn is_lootable_source(guid: &str) -> bool {
    guid.starts_with("Creature-") || guid.starts_with("Vehicle-") || guid.starts_with("GameObject-")
}

/// Parses the item id after `|Hitem:` up to `:`, falling back to `item_id` when positive.
pub(super) fn extract_item_id(item_link: Option<&str>, item_id: Option<i64>) -> Option<i64> {
    if let Some(link) = item_link {
        if let Some(rest) = link.split_once("|Hitem:").map(|(_, r)| r) {
            let digits = rest.split(':').next().unwrap_or_default();
            if let Ok(id) = digits.parse::<i64>() {
                if id > 0 {
                    return Some(id);
                }
            }
        }
    }
    item_id.filter(|&id| id > 0)
}

pub(super) fn has_surname(winner: &str) -> bool {
    let trimmed = winner.trim();
    trimmed.chars().any(char::is_whitespace) && trimmed.split_whitespace().count() >= 2
}

pub(super) fn award_ledger_id(id: &str, undone: bool) -> String {
    if undone {
        format!("{id}|undone")
    } else {
        id.to_string()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LootWindowItem {
    pub item_id: i64,
    pub count: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LootWindow {
    pub source_guid: String,
    pub seen: i64,
    pub items: Vec<LootWindowItem>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ForeverAward {
    pub id: String,
    pub list_code: String,
    pub item_id: i64,
    pub winner: String,
    pub roll_type: String,
    pub roll: Option<i64>,
    pub at: i64,
    pub instance_id: Option<i64>,
    pub loot_master: String,
    pub undone: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ForeverPresence {
    pub list_code: String,
    pub members: Vec<String>,
    pub first: i64,
    pub last: i64,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct ForeverRead {
    pub region: Option<String>,
    pub windows: Vec<LootWindow>,
    pub awards: Vec<ForeverAward>,
    pub presence: Vec<ForeverPresence>,
}

fn value_entries(v: &Value) -> Vec<(Option<String>, &Value)> {
    match v {
        Value::Object(m) => m.iter().map(|(k, x)| (Some(k.clone()), x)).collect(),
        Value::Array(a) => a.iter().map(|x| (None, x)).collect(),
        _ => Vec::new(),
    }
}

fn parse_num(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| v.as_f64().map(|n| n as i64))
}

fn own_character_names(db: &Value) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for (_, c) in value_entries(&db["ownCharacters"]) {
        if let (Some(guid), Some(name)) = (c["guid"].as_str(), c["name"].as_str()) {
            if !guid.is_empty() && !name.is_empty() {
                map.insert(guid.to_string(), name.to_string());
            }
        }
    }
    map
}

pub(super) fn parse_forever_db(db: &Value, warn: &mut dyn FnMut(String)) -> ForeverRead {
    let region_num = parse_num(&db["lastCharacter"]["region"]).or_else(|| {
        value_entries(&db["ownCharacters"])
            .into_iter()
            .find_map(|(_, c)| parse_num(&c["region"]))
    });
    let region = region_num.and_then(region_code).map(String::from);
    let region_label = region.as_deref().unwrap_or("unknown");
    let own_names = own_character_names(db);
    let local = &db["localData"];
    let mut out = ForeverRead { region: region.clone(), ..Default::default() };

    // Loot windows
    for (key, w) in value_entries(&local["lootWindows"]) {
        let Some(obj) = w.as_object() else { continue };
        let source_guid = obj
            .get("sourceGuid")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or(key)
            .unwrap_or_default();
        if !is_lootable_source(&source_guid) {
            continue;
        }
        let Some(seen) = obj.get("seen").and_then(parse_num).filter(|&s| s > 0) else {
            continue;
        };
        let mut items = Vec::new();
        if let Some(raw_items) = obj.get("items") {
            for (_, item) in value_entries(raw_items) {
                let Some(iobj) = item.as_object() else { continue };
                if iobj.get("currencyId").is_some_and(|v| !v.is_null())
                    || iobj.get("questId").is_some_and(|v| !v.is_null())
                {
                    continue;
                }
                let Some(item_id) = extract_item_id(
                    iobj.get("itemLink").and_then(Value::as_str),
                    iobj.get("itemId").and_then(parse_num),
                ) else {
                    continue;
                };
                let count = iobj.get("count").and_then(parse_num).unwrap_or(1).max(1);
                items.push(LootWindowItem { item_id, count });
            }
        }
        if !items.is_empty() {
            out.windows.push(LootWindow { source_guid, seen, items });
        }
    }

    // Awards
    for (key, a) in value_entries(&local["awards"]) {
        let Some(obj) = a.as_object() else { continue };
        let id = obj
            .get("id")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or(key)
            .unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        let Some(list_code) = obj.get("listCode").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(item_id) = extract_item_id(
            obj.get("itemLink").and_then(Value::as_str),
            obj.get("itemId").and_then(parse_num),
        ) else {
            continue;
        };
        let winner = obj.get("winner").and_then(Value::as_str).unwrap_or_default().trim();
        if winner.is_empty() {
            continue;
        }
        if !has_surname(winner) {
            warn(format!("region {region_label}: award {id} names a winner without a surname; not sent."));
            continue;
        }
        let Some(roll_type) = obj.get("rollType").and_then(Value::as_str).filter(|s| !s.is_empty()) else {
            continue;
        };
        let Some(at) = obj.get("at").and_then(parse_num).filter(|&t| t > 0) else {
            continue;
        };
        let heard_from = obj
            .get("heardFrom")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let loot_master = heard_from
            .map(String::from)
            .or_else(|| {
                let guid = obj.get("guid").and_then(Value::as_str).unwrap_or(id.as_str());
                own_names.get(guid).cloned()
            });
        let Some(loot_master) = loot_master else {
            warn(format!(
                "region {region_label}: award {id} has no heardFrom and no own character with its GUID; not sent."
            ));
            continue;
        };
        let roll = obj.get("roll").and_then(parse_num);
        let instance_id = obj.get("instanceId").and_then(parse_num);
        let undone = obj.get("undone").and_then(Value::as_bool).unwrap_or(false);
        out.awards.push(ForeverAward {
            id,
            list_code: list_code.to_string(),
            item_id,
            winner: winner.to_string(),
            roll_type: roll_type.to_string(),
            roll,
            at,
            instance_id,
            loot_master,
            undone,
        });
    }

    // Presence
    for (key, p) in value_entries(&local["presence"]) {
        let Some(obj) = p.as_object() else { continue };
        let list_code = obj
            .get("listCode")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(String::from)
            .or(key)
            .unwrap_or_default();
        if list_code.is_empty() {
            continue;
        }
        let mut members: Vec<String> = obj
            .get("members")
            .map(|m| {
                value_entries(m)
                    .into_iter()
                    .filter_map(|(_, v)| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from))
                    .collect()
            })
            .unwrap_or_default();
        members.sort();
        members.dedup();
        let Some(first) = obj.get("first").and_then(parse_num).filter(|&t| t > 0) else {
            continue;
        };
        let Some(last) = obj.get("last").and_then(parse_num).filter(|&t| t >= first) else {
            continue;
        };
        if !members.is_empty() {
            out.presence.push(ForeverPresence { list_code, members, first, last });
        }
    }

    out
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct LootWindowLedger {
    schema_version: i64,
    done: BTreeSet<String>,
    failures: BTreeMap<String, u32>,
}

impl LootWindowLedger {
    fn path() -> PathBuf {
        store::data_dir().join("wowutils").join("forever-loot-windows.json")
    }

    fn load() -> Self {
        std::fs::read(Self::path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save(&mut self) -> std::io::Result<()> {
        self.schema_version = LEDGER_SCHEMA;
        core::write_atomic(&Self::path(), &serde_json::to_vec(self).unwrap_or_default())
    }

    fn mark_done(&mut self, key: &str) {
        self.done.insert(key.to_string());
        self.failures.remove(key);
    }

    fn record_failure(&mut self, key: &str) -> bool {
        let count = self.failures.entry(key.to_string()).or_insert(0);
        *count += 1;
        if *count >= MAX_TRIES {
            self.done.insert(key.to_string());
            self.failures.remove(key);
            true
        } else {
            false
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct AwardLedger {
    schema_version: i64,
    done: BTreeSet<String>,
    failures: BTreeMap<String, u32>,
    presence_done: BTreeMap<String, i64>,
}

impl AwardLedger {
    fn path() -> PathBuf {
        store::data_dir().join("wowutils").join("forever-awards.json")
    }

    fn load() -> Self {
        std::fs::read(Self::path()).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default()
    }

    fn save(&mut self) -> std::io::Result<()> {
        self.schema_version = LEDGER_SCHEMA;
        core::write_atomic(&Self::path(), &serde_json::to_vec(self).unwrap_or_default())
    }

    fn mark_done(&mut self, key: &str) {
        self.done.insert(key.to_string());
        self.failures.remove(key);
    }

    fn record_failure(&mut self, key: &str) -> bool {
        let count = self.failures.entry(key.to_string()).or_insert(0);
        *count += 1;
        if *count >= MAX_TRIES {
            self.done.insert(key.to_string());
            self.failures.remove(key);
            true
        } else {
            false
        }
    }
}

fn json_string_set(v: &Value) -> HashSet<String> {
    v.as_array()
        .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
        .unwrap_or_default()
}

fn award_json(a: &ForeverAward) -> Value {
    let mut obj = json!({
        "id": a.id,
        "listCode": a.list_code,
        "itemId": a.item_id,
        "winner": a.winner,
        "rollType": a.roll_type,
        "at": a.at,
        "lootMaster": a.loot_master,
        "undone": a.undone,
    });
    if let Some(r) = a.roll {
        obj["roll"] = json!(r);
    }
    if let Some(inst) = a.instance_id {
        obj["instanceId"] = json!(inst);
    }
    obj
}

fn presence_json(p: &ForeverPresence) -> Value {
    json!({
        "listCode": p.list_code,
        "members": p.members,
        "first": p.first,
        "last": p.last,
    })
}

impl Inner {
    pub(super) fn sync_forever(&self, force: bool) -> Result<(), ApiError> {
        let now = core::now_unix();
        if !force && now < self.st.lock().unwrap().next_forever_sync {
            return Ok(());
        }
        let cfg = self.cfg.lock().unwrap().clone();
        let mut by_region: BTreeMap<String, ForeverRead> = BTreeMap::new();
        let mut found_forever = false;

        for f in self.env.flavors() {
            if !core::wow::is_forever(&f) {
                continue;
            }
            found_forever = true;
            for (account, sv) in f.accounts() {
                let key = format!("{}/{account}", f.folder);
                if cfg.disabled_accounts.contains(&key) {
                    continue;
                }
                let file = sv.join(format!("{}.lua", super::ADDON));
                if !file.is_file() {
                    continue;
                }
                let Ok(src) = std::fs::read(&file) else { continue };
                let Some(db) = lua::read_global(&src, "WowUtilsDB").ok().flatten() else { continue };
                let db = lua::to_json(&db);
                let mut warnings = Vec::new();
                let parsed = parse_forever_db(&db, &mut |m| warnings.push(m));
                for w in warnings {
                    self.common.warn(w);
                }
                let Some(region) = parsed.region else { continue };
                let entry = by_region.entry(region.clone()).or_insert_with(|| ForeverRead {
                    region: Some(region),
                    ..Default::default()
                });
                entry.windows.extend(parsed.windows);
                entry.awards.extend(parsed.awards);
                entry.presence.extend(parsed.presence);
            }
        }

        if !found_forever {
            return Ok(());
        }

        let mut window_ledger = LootWindowLedger::load();
        let mut award_ledger = AwardLedger::load();
        let mut windows_sent_total = 0usize;
        let mut awards_sent_total = 0usize;
        let mut windows_dirty = false;
        let mut awards_dirty = false;

        for (region, data) in by_region {
            // 1. Loot windows
            let mut seen_guids = HashSet::new();
            let pending_windows: Vec<&LootWindow> = data
                .windows
                .iter()
                .filter(|w| !window_ledger.done.contains(&w.source_guid) && seen_guids.insert(&w.source_guid))
                .collect();

            for chunk in pending_windows.chunks(WINDOW_BATCH) {
                let offer = json!({
                    "schemaVersion": 1,
                    "region": region,
                    "windows": chunk.iter().map(|w| json!({ "sourceGuid": w.source_guid })).collect::<Vec<_>>(),
                });
                let resp = match self.call(self.http.post(format!("{API_BASE}/bridge/v1/forever/loot-windows/offer")).json(&offer)) {
                    Err(ApiError::Status(429, _)) => {
                        self.common.warn("WowUtils is busy right now, so your WoW Forever loot will go out a little later.");
                        self.st.lock().unwrap().next_forever_sync = now + RATE_LIMIT_WAIT;
                        self.st.lock().unwrap().forever_loot_status = "Rate-limited, retrying shortly".into();
                        if windows_dirty {
                            let _ = window_ledger.save();
                        }
                        if awards_dirty {
                            let _ = award_ledger.save();
                        }
                        return Ok(());
                    }
                    r => r?,
                };
                let body: Value = resp.json()?;
                let want = json_string_set(&body["want"]);
                let mut to_send = Vec::new();
                for w in chunk {
                    if want.contains(&w.source_guid) {
                        to_send.push(*w);
                    } else {
                        window_ledger.mark_done(&w.source_guid);
                        windows_dirty = true;
                    }
                }
                if to_send.is_empty() {
                    continue;
                }
                let payload = json!({
                    "schemaVersion": 1,
                    "region": region,
                    "windows": to_send.iter().map(|w| json!({
                        "sourceGuid": w.source_guid,
                        "seen": w.seen,
                        "items": w.items.iter().map(|i| json!({
                            "itemId": i.item_id,
                            "count": i.count,
                        })).collect::<Vec<_>>(),
                    })).collect::<Vec<_>>(),
                });
                let resp = match self.call(self.http.post(format!("{API_BASE}/bridge/v1/forever/loot-windows")).json(&payload)) {
                    Err(ApiError::Status(429, _)) => {
                        self.common.warn("WowUtils is busy right now, so your WoW Forever loot will go out a little later.");
                        self.st.lock().unwrap().next_forever_sync = now + RATE_LIMIT_WAIT;
                        self.st.lock().unwrap().forever_loot_status = "Rate-limited, retrying shortly".into();
                        if windows_dirty {
                            let _ = window_ledger.save();
                        }
                        if awards_dirty {
                            let _ = award_ledger.save();
                        }
                        return Ok(());
                    }
                    r => r?,
                };
                let r: Value = resp.json()?;
                let mut done_ids = HashSet::new();
                for k in ["stored", "held", "recorded", "expired", "rejectedWindows"] {
                    done_ids.extend(json_string_set(&r[k]));
                }
                for id in &done_ids {
                    window_ledger.mark_done(id);
                    windows_dirty = true;
                }
                let sent_ok = json_string_set(&r["stored"]).len() + json_string_set(&r["held"]).len();
                windows_sent_total += sent_ok;
                let failed = json_string_set(&r["failed"]);
                let mut gave_up = 0usize;
                for id in &failed {
                    if window_ledger.record_failure(id) {
                        gave_up += 1;
                    }
                    windows_dirty = true;
                }
                if gave_up > 0 {
                    self.common.warn(format!(
                        "{gave_up} WoW Forever kills and chests couldn't be saved on the site after three tries, so this app stopped sending it."
                    ));
                }
            }

            // 2. Awards and presence
            let mut seen_awards = HashSet::new();
            let pending_awards: Vec<(&ForeverAward, String)> = data
                .awards
                .iter()
                .filter_map(|a| {
                    let lid = award_ledger_id(&a.id, a.undone);
                    if !award_ledger.done.contains(&lid) && seen_awards.insert(lid.clone()) {
                        Some((a, lid))
                    } else {
                        None
                    }
                })
                .collect();
            let mut seen_presence = HashSet::new();
            let pending_presence: Vec<&ForeverPresence> = data
                .presence
                .iter()
                .filter(|p| {
                    award_ledger.presence_done.get(&p.list_code) != Some(&p.last)
                        && seen_presence.insert(&p.list_code)
                })
                .collect();

            if !pending_awards.is_empty() || !pending_presence.is_empty() {
                for chunk_idx in 0..pending_awards.len().max(1).div_ceil(AWARD_BATCH) {
                    let a_chunk = if pending_awards.is_empty() {
                        &[][..]
                    } else {
                        let start = chunk_idx * AWARD_BATCH;
                        let end = (start + AWARD_BATCH).min(pending_awards.len());
                        &pending_awards[start..end]
                    };
                    let p_chunk = if chunk_idx == 0 {
                        pending_presence.as_slice()
                    } else {
                        &[][..]
                    };
                    let offer = json!({
                        "schemaVersion": 1,
                        "region": region,
                        "ids": a_chunk.iter().map(|(_, lid)| lid.as_str()).collect::<Vec<_>>(),
                        "presence": p_chunk.iter().map(|p| p.list_code.as_str()).collect::<Vec<_>>(),
                    });
                    let resp = match self.call(self.http.post(format!("{API_BASE}/bridge/v1/forever/awards/offer")).json(&offer)) {
                        Err(ApiError::Status(429, _)) => {
                            self.common.warn("WowUtils is busy right now, so your WoW Forever loot awards will go out a little later.");
                            self.st.lock().unwrap().next_forever_sync = now + RATE_LIMIT_WAIT;
                            self.st.lock().unwrap().forever_awards_status = "Rate-limited, retrying shortly".into();
                            if windows_dirty {
                                let _ = window_ledger.save();
                            }
                            if awards_dirty {
                                let _ = award_ledger.save();
                            }
                            return Ok(());
                        }
                        r => r?,
                    };
                    let body: Value = resp.json()?;
                    let want = json_string_set(&body["want"]);
                    let want_presence = json_string_set(&body["wantPresence"]);
                    let mut to_send_awards = Vec::new();
                    for (a, lid) in a_chunk {
                        if want.contains(lid) || want.contains(&a.id) {
                            to_send_awards.push((*a, lid.as_str()));
                        } else {
                            award_ledger.mark_done(lid);
                            awards_dirty = true;
                        }
                    }
                    let mut to_send_presence = Vec::new();
                    for p in p_chunk {
                        if want_presence.contains(&p.list_code) {
                            to_send_presence.push(*p);
                        } else {
                            award_ledger.presence_done.insert(p.list_code.clone(), p.last);
                            awards_dirty = true;
                        }
                    }
                    if to_send_awards.is_empty() && to_send_presence.is_empty() {
                        continue;
                    }
                    let payload = json!({
                        "schemaVersion": 1,
                        "region": region,
                        "awards": to_send_awards.iter().map(|(a, _)| award_json(a)).collect::<Vec<_>>(),
                        "presence": to_send_presence.iter().map(|p| presence_json(p)).collect::<Vec<_>>(),
                    });
                    let resp = match self.call(self.http.post(format!("{API_BASE}/bridge/v1/forever/awards")).json(&payload)) {
                        Err(ApiError::Status(429, _)) => {
                            self.common.warn("WowUtils is busy right now, so your WoW Forever loot awards will go out a little later.");
                            self.st.lock().unwrap().next_forever_sync = now + RATE_LIMIT_WAIT;
                            self.st.lock().unwrap().forever_awards_status = "Rate-limited, retrying shortly".into();
                            if windows_dirty {
                                let _ = window_ledger.save();
                            }
                            if awards_dirty {
                                let _ = award_ledger.save();
                            }
                            return Ok(());
                        }
                        r => r?,
                    };
                    let r: Value = resp.json()?;
                    let mut done_ids = HashSet::new();
                    for k in ["stored", "held", "duplicate", "rejected"] {
                        done_ids.extend(json_string_set(&r[k]));
                    }
                    for (a, lid) in &to_send_awards {
                        if done_ids.contains(*lid) || done_ids.contains(&a.id) {
                            award_ledger.mark_done(lid);
                            awards_dirty = true;
                        }
                    }
                    let rejected = json_string_set(&r["rejected"]);
                    if !rejected.is_empty() {
                        self.common.warn(format!(
                            "{} awards rejected, not sent again: {}",
                            rejected.len(),
                            rejected.into_iter().collect::<Vec<_>>().join(", ")
                        ));
                    }
                    awards_sent_total += json_string_set(&r["stored"]).len() + json_string_set(&r["held"]).len();
                    let failed = json_string_set(&r["failed"]);
                    let mut gave_up = 0usize;
                    for (a, lid) in &to_send_awards {
                        if failed.contains(*lid) || failed.contains(&a.id) {
                            if award_ledger.record_failure(lid) {
                                gave_up += 1;
                            }
                            awards_dirty = true;
                        }
                    }
                    if gave_up == 1 {
                        self.common.warn(
                            "1 WoW Forever loot award couldn't be saved on the site after three tries, so this app stopped sending it.",
                        );
                    } else if gave_up > 1 {
                        self.common.warn(format!(
                            "{gave_up} WoW Forever loot awards couldn't be saved on the site after three tries, so this app stopped sending them."
                        ));
                    }
                    let failed_presence = json_string_set(&r["failedPresence"]);
                    for p in &to_send_presence {
                        if !failed_presence.contains(&p.list_code) {
                            award_ledger.presence_done.insert(p.list_code.clone(), p.last);
                            awards_dirty = true;
                        }
                    }
                }
            }
        }

        if windows_dirty {
            if let Err(e) = window_ledger.save() {
                self.common.error(format!("couldn't save the loot window ledger: {e}"));
            }
        }
        if awards_dirty {
            if let Err(e) = award_ledger.save() {
                self.common.error(format!("couldn't save the award ledger: {e}"));
            }
        }

        if windows_sent_total == 1 {
            self.common.good("Sent the loot from 1 WoW Forever kill or chest to WowUtils.");
        } else if windows_sent_total > 1 {
            self.common.good(format!("Sent the loot from {windows_sent_total} WoW Forever kills and chests to WowUtils."));
        }
        if awards_sent_total == 1 {
            self.common.good("Sent 1 WoW Forever loot award to WowUtils.");
        } else if awards_sent_total > 1 {
            self.common.good(format!("Sent {awards_sent_total} WoW Forever loot awards to WowUtils."));
        }

        let mut st = self.st.lock().unwrap();
        st.next_forever_sync = now + SYNC_POLL;
        st.forever_loot_status = if windows_sent_total > 0 {
            format!("Sent {windows_sent_total} kill(s)/chest(s) at {}", core::fmt_time(now))
        } else {
            "Up to date".into()
        };
        st.forever_awards_status = if awards_sent_total > 0 {
            format!("Sent {awards_sent_total} award(s) at {}", core::fmt_time(now))
        } else {
            "Up to date".into()
        };
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn region_and_source_helpers() {
        assert_eq!(region_code(1), Some("us"));
        assert_eq!(region_code(2), Some("kr"));
        assert_eq!(region_code(3), Some("eu"));
        assert_eq!(region_code(4), Some("tw"));
        assert_eq!(region_code(5), None);

        assert!(is_lootable_source("Creature-0-1-2-3-4-5"));
        assert!(is_lootable_source("Vehicle-0-1"));
        assert!(is_lootable_source("GameObject-0-1"));
        assert!(!is_lootable_source("Player-1-2"));

        assert_eq!(extract_item_id(Some("|cffffffff|Hitem:12345:0:0|h[X]|h|r"), Some(99)), Some(12345));
        assert_eq!(extract_item_id(Some("|Hitem:0::|h[X]|h|r"), Some(99)), Some(99));
        assert_eq!(extract_item_id(None, Some(0)), None);

        assert!(has_surname("Jane Doe"));
        assert!(!has_surname("Jane"));
        assert!(!has_surname("  Jane  "));

        assert_eq!(award_ledger_id("abc", false), "abc");
        assert_eq!(award_ledger_id("abc", true), "abc|undone");
    }

    #[test]
    fn parses_forever_local_data() {
        let db = json!({
            "lastCharacter": { "region": 3 },
            "ownCharacters": {
                "1": { "guid": "Player-1", "name": "Leader" }
            },
            "localData": {
                "lootWindows": {
                    "Creature-0-1": {
                        "seen": 1000,
                        "items": [
                            { "itemLink": "|Hitem:111:0|h[Sword]|h|r", "count": 2 },
                            { "itemId": 222, "currencyId": 5, "count": 1 },
                            { "itemId": 333, "questId": 9, "count": 1 }
                        ]
                    },
                    "Player-99": { "seen": 1000, "items": [{ "itemId": 444 }] }
                },
                "awards": {
                    "a1": {
                        "listCode": "LIST1",
                        "itemLink": "|Hitem:555:0|h[Helm]|h|r",
                        "winner": "Jane Doe",
                        "rollType": "ms",
                        "roll": 88,
                        "at": 1001,
                        "instanceId": 409,
                        "heardFrom": "Ml"
                    },
                    "a2": {
                        "listCode": "LIST1",
                        "itemId": 556,
                        "winner": "SingleName",
                        "rollType": "ms",
                        "at": 1002,
                        "heardFrom": "Ml"
                    },
                    "Player-1": {
                        "listCode": "LIST1",
                        "itemId": 557,
                        "winner": "Bob Smith",
                        "rollType": "os",
                        "at": 1003,
                        "undone": true
                    },
                    "a4": {
                        "listCode": "LIST1",
                        "itemId": 558,
                        "winner": "Bob Smith",
                        "rollType": "os",
                        "at": 1004
                    }
                },
                "presence": {
                    "LIST1": {
                        "members": ["Jane Doe", "Bob Smith", "Jane Doe"],
                        "first": 1000,
                        "last": 1050
                    }
                }
            }
        });
        let mut warnings = Vec::new();
        let parsed = parse_forever_db(&db, &mut |w| warnings.push(w));
        assert_eq!(parsed.region.as_deref(), Some("eu"));
        assert_eq!(parsed.windows.len(), 1);
        assert_eq!(parsed.windows[0].items, vec![LootWindowItem { item_id: 111, count: 2 }]);
        assert_eq!(parsed.awards.len(), 2);
        let a1 = parsed.awards.iter().find(|a| a.id == "a1").unwrap();
        assert_eq!(a1.item_id, 555);
        assert_eq!(a1.loot_master, "Ml");
        let p1 = parsed.awards.iter().find(|a| a.id == "Player-1").unwrap();
        assert_eq!(p1.loot_master, "Leader");
        assert!(p1.undone);
        assert_eq!(parsed.presence.len(), 1);
        assert_eq!(parsed.presence[0].members, vec!["Bob Smith", "Jane Doe"]);
        assert_eq!(warnings.len(), 2);
        assert!(warnings[0].contains("without a surname"));
        assert!(warnings[1].contains("no heardFrom"));
    }

    #[test]
    fn ledgers_track_done_and_give_up_after_three_failures() {
        let mut wl = LootWindowLedger::default();
        assert!(!wl.record_failure("w1"));
        assert!(!wl.record_failure("w1"));
        assert!(wl.record_failure("w1"));
        assert!(wl.done.contains("w1"));
        assert!(!wl.failures.contains_key("w1"));

        let mut al = AwardLedger::default();
        al.mark_done("a1");
        assert!(al.done.contains("a1"));
        assert!(!al.record_failure("a2"));
        assert!(!al.record_failure("a2"));
        assert!(al.record_failure("a2"));
        assert!(al.done.contains("a2"));
    }
}
