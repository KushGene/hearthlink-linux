//! WowUtils: what the WowUtils Bridge 1.3.0 does. It sends the character data the
//! `wowutils` addon collects (gear, vault, currencies, quests…) to wowutils.com, and
//! brings each selected raid group's wishlists and droptimizers back into the game by
//! writing the `wowutils_data` addon's `data.lua`.
//!
//! It checks in with the site (`/bridge/v1/heartbeat`) the way the Bridge does, which
//! tells it which groups changed and when to come back, sends RCLootCouncil's loot history
//! for retail groups whose admins allow it (see [`loot_history`]), and sends WoW Forever
//! loot windows, awards and presence (see [`forever`]).
//!
//! Reverse engineered from the Bridge (NativeAOT build) and checked against files a real
//! Bridge install wrote. The Bridge's config also has an (empty, unused) `connectors`
//! section; 1.3.0 has no code behind it, so there's nothing to port.

mod forever;
mod loot_history;
mod rclc;

use super::{Meta, Service};
use crate::core::lua;
use crate::core::oauth::url_encode;
use crate::core::{self, store, Common, Env, Health};
use eframe::egui;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

pub static META: Meta = Meta {
    id: "wowutils",
    name: "WowUtils",
    tagline: "Character data and raid wishlists for wowutils.com",
    tagline_de: "Charakterdaten und Raid-Wunschlisten für wowutils.com",
    icon: include_bytes!("../../../assets/icons/wowutils.png"),
    website: "https://wowutils.com/bridge",
    upstream_app: "WowUtils Bridge",
    ported_version: "1.3.0",
    upstream_url: "https://wowutils.com/bridge",
    runs_official: false,
};

const API_BASE: &str = "https://api.wowutils.com";
const WEB_BASE: &str = "https://wowutils.com/viserio-cooldowns";
const BRIDGE_GAMES_HEADER: &str = "retail,forever";
const ADDON: &str = "wowutils";
const DATA_ADDON: &str = "wowutils_data";
/// The Bridge writes this into every data.lua; keeping it lets people switch between
/// the Bridge and this app without either refusing the other's file.
const GENERATED_MARK: &str = "-- WowUtils Bridge generated file. Do not edit.";
const DATA_SCHEMA: i64 = 4;
/// `schemaVersion` of the character upload (Bridge 1.3.0 sends v2 with `game`, roster filtering and `items`).
const UPLOAD_SCHEMA: i64 = 2;
const DEFAULT_POLL: i64 = 300;
/// Data the site refused is sent again only when it changes, or after this long.
const REFUSED_RETRY: i64 = 6 * 3600;
const MIN_POLL: i64 = 60;

const DEFAULT_INTERFACE: &str = "120007";
const DATA_TOC_BODY: &str = "## Title: wowutils_data\n## Notes: wowutils desktop data\n## Author: Ironi\n## Version: 0.0.1\n## IconTexture: Interface\\AddOns\\wowutils\\media\\logo.png\n## DefaultState: enabled\n## Category: wowutils\n\ncore.lua\ndata.lua\n";
const DATA_CORE: &str = "local addon_name, ns = ...\n\nWowUtilsPublicDataAPI = {}\n\nWowUtilsPublicDataAPI.GetFullData = function()\n    return ns.data\nend\n";

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Config {
    enabled: bool,
    token: String,
    device_id: String,
    battletag: String,
    /// Raid groups whose wishlists go into the game.
    selected_groups: Vec<String>,
    /// Raid groups that get RCLootCouncil's loot history.
    loot_history_groups: Vec<String>,
    /// Last known `game` ("retail" / "forever") for each group id.
    group_games: BTreeMap<String, String>,
    /// Account folders (`<flavor>/<account>`) whose characters are not sent.
    disabled_accounts: Vec<String>,
    /// Per account: hash of the last character data the site accepted.
    sent_hashes: BTreeMap<String, String>,
    last_upload: i64,
    /// Whether the group choice of a Windows Bridge install was looked for already.
    imported_bridge: bool,
    /// Hide the "missing in some WoW versions" addon notice.
    dismiss_partial_addon: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct Group {
    #[serde(rename = "groupId")]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default, rename = "canImportLootHistory")]
    can_import_loot_history: bool,
    /// Version (ETag) of the group's data; the heartbeat says when it changed.
    #[serde(default)]
    version: Value,
    #[serde(default)]
    changed: bool,
    #[serde(default)]
    role: String,
    #[serde(default)]
    game: String,
    #[serde(default)]
    region: String,
    #[serde(default, rename = "rulesetId")]
    ruleset_id: Option<Value>,
}

/// One raid group's data as the site sent it (`/bridge/v1/groups/{id}/loot`).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct GroupData {
    etag: String,
    fetched_at: i64,
    payload: String,
}

#[derive(Default)]
struct State {
    groups: Option<Vec<Group>>,
    next_groups_poll: i64,
    next_data_poll: i64,
    next_upload: i64,
    signing_in: Option<String>,
    /// Account key -> (file mtime, characters, last status line) for the page.
    accounts: Vec<AccountView>,
    /// Account key -> (content hash, when) the site last refused, so the same data isn't
    /// sent again and again.
    refused: BTreeMap<String, (String, i64)>,
    /// The server answered the heartbeat with 404: pace by the older polling instead.
    no_heartbeat: bool,
    next_heartbeat: i64,
    /// The heartbeat's say on character uploads: "all", "own" or "none", and not before when.
    upload_scope: String,
    upload_not_before: i64,
    said_nothing_new: bool,
    /// Loot history state per group, for the page.
    loot: BTreeMap<String, loot_history::GroupStatus>,
    next_forever_sync: i64,
    forever_loot_status: String,
    forever_awards_status: String,
    /// Per-flavor cache of `(display_name, is_forever, has_wowutils_addon)`.
    addon_flavors: Vec<(String, bool, bool)>,
}

#[derive(Clone)]
struct AccountView {
    key: String,
    flavor: String,
    account: String,
    characters: usize,
    file_time: i64,
    status: String,
    /// `wowutils.lua`'s SavedVariables folder, and the characters' roster keys
    /// (`droptimizerKey`), for the heartbeat's roster coverage.
    sv_dir: PathBuf,
    own_keys: Vec<String>,
    other_keys: Vec<String>,
    /// Data the site doesn't have yet.
    pending: bool,
}

pub struct WowUtils {
    inner: Arc<Inner>,
}

struct Inner {
    env: Arc<Env>,
    common: Arc<Common>,
    cfg: Mutex<Config>,
    st: Mutex<State>,
    rclc: Mutex<loot_history::RclcCache>,
    http: reqwest::blocking::Client,
}

impl WowUtils {
    pub fn new(env: Arc<Env>) -> Self {
        let mut cfg: Config = store::load("wowutils");
        // Older builds could store a group twice.
        for list in [&mut cfg.selected_groups, &mut cfg.loot_history_groups] {
            let mut seen = std::collections::HashSet::new();
            list.retain(|id| seen.insert(id.clone()));
        }
        let ua = format!("WowUtilsBridge/{} (Linux; hearthlink {})", META.ported_version, env!("CARGO_PKG_VERSION"));
        Self {
            inner: Arc::new(Inner {
                env,
                common: Arc::new(Common::default()),
                cfg: Mutex::new(cfg),
                st: Mutex::new(State::default()),
                rclc: Mutex::new(Default::default()),
                http: core::http_client(&ua, 60),
            }),
        }
    }
}

#[derive(Debug)]
enum ApiError {
    SignedOut,
    Upgrade,
    Status(u16, String),
    Other(anyhow::Error),
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            ApiError::SignedOut => write!(f, "logged out"),
            ApiError::Upgrade => write!(f, "WowUtils wants a newer Bridge than the one this app is based on"),
            ApiError::Status(c, body) if body.is_empty() => write!(f, "server returned {c}"),
            ApiError::Status(c, body) => write!(f, "server returned {c}: {body}"),
            ApiError::Other(e) => write!(f, "{}", core::friendly_error(e)),
        }
    }
}

impl From<reqwest::Error> for ApiError {
    fn from(e: reqwest::Error) -> Self {
        ApiError::Other(e.into())
    }
}

fn error_text(body: &str) -> String {
    serde_json::from_str::<Value>(body)
        .ok()
        .and_then(|v| ["message", "error", "detail", "title"].iter().find_map(|k| v[*k].as_str().map(String::from)))
        .unwrap_or_else(|| body.chars().take(2000).collect())
}

impl Inner {
    fn save(&self) {
        store::save("wowutils", &*self.cfg.lock().unwrap());
    }

    fn token(&self) -> Option<String> {
        let t = self.cfg.lock().unwrap().token.clone();
        (!t.is_empty()).then_some(t)
    }

    /// Sends a request with the device token; maps the Bridge's special answers.
    fn call(&self, req: reqwest::blocking::RequestBuilder) -> Result<reqwest::blocking::Response, ApiError> {
        let token = self.token().ok_or(ApiError::SignedOut)?;
        let resp = req
            .bearer_auth(token)
            .header("X-WowUtils-Bridge-Games", BRIDGE_GAMES_HEADER)
            .send()?;
        match resp.status().as_u16() {
            401 => {
                self.signed_out("You've been logged out. Log in to link this device again.");
                Err(ApiError::SignedOut)
            }
            426 => Err(ApiError::Upgrade),
            s if s >= 400 => {
                let body = resp.text().unwrap_or_default();
                Err(ApiError::Status(s, error_text(&body)))
            }
            _ => Ok(resp),
        }
    }

    fn signed_out(&self, why: &str) {
        let mut c = self.cfg.lock().unwrap();
        if c.token.is_empty() {
            return;
        }
        c.token.clear();
        drop(c);
        self.save();
        self.common.warn(why);
        self.env.notify("WowUtils", why);
    }

    // ---- signing in --------------------------------------------------------------

    /// The Bridge's sign-in: PKCE in the browser, the site redirects to a listener on
    /// 127.0.0.1, then the code is exchanged at `/bridge/v1/token`.
    fn sign_in(self: &Arc<Self>) {
        let c = &self.common;
        let pkce = core::oauth::Pkce::new();
        let (verifier, challenge, state) = (pkce.verifier, pkce.challenge, pkce.state);
        let listener = match std::net::TcpListener::bind("127.0.0.1:0") {
            Ok(l) => l,
            Err(e) => return c.error(format!("Couldn't start the login listener: {e}")),
        };
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
        let redirect = format!("http://127.0.0.1:{port}/callback");
        let device = core::oauth::device_name();
        let enc = |s: &str| url_encode(s);
        let url = format!(
            "{WEB_BASE}/bridge/link?code_challenge={}&state={}&redirect_uri={}&device_name={}&os={}",
            enc(&challenge),
            enc(&state),
            enc(&redirect),
            enc(&device),
            enc("Linux")
        );
        self.st.lock().unwrap().signing_in = Some(url.clone());
        self.common.repaint();
        c.info("Opening your browser to log in to WowUtils…");
        if let Err(e) = open::that(&url) {
            c.warn(format!("Couldn't open the browser ({e}). Use \"Copy link\" and open it yourself."));
        }
        let cancelled = || self.st.lock().unwrap().signing_in.is_none();
        let result = core::oauth::wait_for_callback(&listener, &state, &cancelled, core::oauth::Finish::Page);
        self.st.lock().unwrap().signing_in = None;
        let code = match result {
            Ok(Some(code)) => code,
            Ok(None) => return c.info("Login was cancelled."),
            Err(e) => return c.error(format!("Couldn't finish logging in: {e}")),
        };
        let r = self
            .http
            .post(format!("{API_BASE}/bridge/v1/token"))
            .json(&json!({ "code": code, "code_verifier": verifier }))
            .send()
            .and_then(|r| r.error_for_status())
            .and_then(|r| r.json::<Value>());
        match r {
            Ok(v) if v["token"].as_str().is_some_and(|t| !t.is_empty()) => {
                let mut cfg = self.cfg.lock().unwrap();
                cfg.token = v["token"].as_str().unwrap_or_default().into();
                cfg.device_id = v["deviceId"].as_str().unwrap_or_default().into();
                cfg.battletag = v["battletag"].as_str().unwrap_or_default().into();
                let who = cfg.battletag.clone();
                drop(cfg);
                self.save();
                c.good(format!("Logged in as {who}."));
                let mut st = self.st.lock().unwrap();
                st.next_groups_poll = 0;
                st.next_heartbeat = 0;
                st.next_upload = 0;
                drop(st);
                c.wake();
            }
            Ok(_) => c.error("The token exchange at wowutils.com didn't succeed."),
            Err(e) => c.error(format!("The token exchange at wowutils.com didn't succeed: {}", core::friendly_error(&e))),
        }
    }

    fn sign_out(&self) {
        if self.token().is_some() {
            let _ = self.call(self.http.post(format!("{API_BASE}/bridge/v1/revoke")));
        }
        let mut c = self.cfg.lock().unwrap();
        c.token.clear();
        c.device_id.clear();
        drop(c);
        self.save();
        self.st.lock().unwrap().groups = None;
        self.common.info("Logged out.");
    }

    // ---- raid groups ---------------------------------------------------------------

    fn refresh_groups(&self) -> Result<(), ApiError> {
        let v: Value = self.call(self.http.get(format!("{API_BASE}/bridge/v1/groups")))?.json()?;
        // An unexpected answer must not look like "no groups": that would drop the selection.
        let groups: Vec<Group> = serde_json::from_value(v["groups"].clone())
            .map_err(|e| ApiError::Other(anyhow::anyhow!("unexpected group list from WowUtils: {e}")))?;
        let poll = v["nextPollSeconds"].as_i64().unwrap_or(DEFAULT_POLL).max(MIN_POLL);
        self.st.lock().unwrap().next_groups_poll = core::now_unix() + poll;
        self.apply_groups(groups);
        Ok(())
    }

    /// Takes a fresh group list (from the group poll or the heartbeat).
    fn apply_groups(&self, groups: Vec<Group>) {
        self.st.lock().unwrap().groups = Some(groups.clone());
        let mut c = self.cfg.lock().unwrap();
        let mut changed = false;
        // Only once: a Windows Bridge's choice seeds an empty selection, later changes are the user's.
        if !c.imported_bridge {
            c.imported_bridge = true;
            changed = true;
            let (wishlists, loot) = bridge_selected_groups();
            let known = |ids: Vec<String>| -> Vec<String> {
                ids.into_iter().filter(|id| groups.iter().any(|g| &g.id == id)).collect()
            };
            if c.selected_groups.is_empty() {
                c.selected_groups = known(wishlists);
                if !c.selected_groups.is_empty() {
                    self.common.info(format!(
                        "Took over the raid group choice of your WowUtils Bridge install ({} group(s)).",
                        c.selected_groups.len()
                    ));
                }
            }
            if c.loot_history_groups.is_empty() {
                c.loot_history_groups = known(loot);
            }
        }
        // Groups the user left disappear from the selection.
        let cm = &mut *c;
        for g in &groups {
            if !g.game.is_empty() && cm.group_games.get(&g.id).map(String::as_str) != Some(g.game.as_str()) {
                cm.group_games.insert(g.id.clone(), g.game.clone());
                changed = true;
            }
        }
        for list in [&mut cm.selected_groups, &mut cm.loot_history_groups] {
            let before = list.len();
            list.retain(|id| groups.iter().any(|g| &g.id == id));
            changed |= list.len() != before;
        }
        drop(c);
        if changed {
            self.save();
        }
    }

    // ---- heartbeat ---------------------------------------------------------------------

    /// Checks in with the site like the Bridge: what this computer has and which group data
    /// it holds; the answer lists the groups (and which changed), how to pace uploads and
    /// when to check in again. `Ok(false)` = the server has no heartbeat.
    fn heartbeat(&self) -> Result<bool, ApiError> {
        let cfg = self.cfg.lock().unwrap().clone();
        let views = self.st.lock().unwrap().accounts.clone();
        let mut selected: Vec<String> = Vec::new();
        for id in cfg.selected_groups.iter().chain(&cfg.loot_history_groups) {
            if !selected.contains(id) && selected.len() < 50 {
                selected.push(id.clone());
            }
        }
        let rosters: BTreeMap<String, std::collections::HashSet<String>> = selected
            .iter()
            .map(|id| {
                let keys = group_payload(id)
                    .map(|p| roster_entries(&p).into_iter().map(|(n, realm)| format!("{n}-{realm}")).collect())
                    .unwrap_or_default();
                (id.clone(), keys)
            })
            .collect();
        let accounts: Vec<Value> = views
            .iter()
            .filter(|a| !cfg.disabled_accounts.contains(&a.key))
            .take(10)
            .map(|a| {
                let coverage: Map<String, Value> = rosters
                    .iter()
                    .map(|(id, roster)| {
                        let on = |k: &&String| roster.contains(k.as_str());
                        let own: std::collections::HashSet<&String> = a.own_keys.iter().filter(on).collect();
                        let seen: std::collections::HashSet<&String> =
                            a.own_keys.iter().chain(&a.other_keys).filter(on).collect();
                        (id.clone(), json!({ "seen": seen.len(), "own": own.len() }))
                    })
                    .collect();
                let mut o = json!({ "key": account_key(&a.sv_dir), "rosterCoverage": coverage });
                let written = mtime(&a.sv_dir.join(format!("{ADDON}.lua")));
                if written > 0 && written <= 4_102_444_800 {
                    o["lastFileWriteAt"] = json!(written);
                }
                o
            })
            .collect();
        let group_versions: Map<String, Value> =
            selected.iter().filter_map(|id| group_version(id).map(|v| (id.clone(), Value::String(v)))).collect();
        let running = core::wow::running_games();
        let flavors = self.env.flavors();
        let running_games = running_game_tags(&running, &flavors);
        let body = json!({
            "schemaVersion": 1,
            "appVersion": META.ported_version,
            "wowRunning": !running.is_empty(),
            "runningGames": running_games,
            "selectedGroupIds": selected,
            "groupVersions": group_versions,
            "accounts": accounts,
            "pendingUpload": views.iter().any(|a| a.pending) || self.files_changed(),
        });
        let resp = match self.call(self.http.post(format!("{API_BASE}/bridge/v1/heartbeat")).json(&body)) {
            Err(ApiError::Status(404, _)) => return Ok(false),
            r => r?,
        };
        let v: Value = resp.json()?;
        let now = core::now_unix();
        let next = v["nextHeartbeatSeconds"].as_i64().unwrap_or(900).clamp(MIN_POLL, 3600);
        let groups: Vec<Group> = serde_json::from_value(v["groups"].clone())
            .map_err(|e| ApiError::Other(anyhow::anyhow!("unexpected heartbeat answer from WowUtils: {e}")))?;
        let changed: Vec<String> = groups
            .iter()
            .filter(|g| g.changed && (cfg.selected_groups.contains(&g.id) || cfg.loot_history_groups.contains(&g.id)))
            .map(|g| g.id.clone())
            .collect();
        self.apply_groups(groups);
        let mut st = self.st.lock().unwrap();
        st.next_heartbeat = now + next;
        st.next_groups_poll = now + next;
        st.upload_scope = v["upload"]["scope"].as_str().unwrap_or("all").to_string();
        st.upload_not_before = match v["upload"]["notBeforeSeconds"].as_i64() {
            Some(n) if n > 0 => now + n,
            _ => 0,
        };
        // Group data is fetched when the site says it changed (or this app has none yet).
        let missing = cfg.selected_groups.iter().chain(&cfg.loot_history_groups).any(|id| group_version(id).is_none());
        if !changed.is_empty() || missing {
            st.next_data_poll = 0;
            st.said_nothing_new = false;
        } else {
            st.next_data_poll = now + next;
            if !st.said_nothing_new && !cfg.selected_groups.is_empty() {
                st.said_nothing_new = true;
                drop(st);
                self.common.info("Checked in with WowUtils, nothing new for your groups.");
            }
        }
        Ok(true)
    }

    fn group_cache_path(id: &str) -> PathBuf {
        store::data_dir().join("wowutils").join(format!("group-{id}.json"))
    }

    /// Fetches a group's wishlists (`If-None-Match`, so unchanged data costs nothing).
    /// Returns whether it changed and the server's wish for the next poll.
    fn fetch_group(&self, id: &str) -> Result<(bool, Option<i64>), ApiError> {
        let path = Self::group_cache_path(id);
        let cached: GroupData = std::fs::read(&path).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let mut req = self.http.get(format!("{API_BASE}/bridge/v1/groups/{}/loot", url_encode(id)));
        if !cached.etag.is_empty() && !cached.payload.is_empty() {
            req = req.header("If-None-Match", &cached.etag);
        }
        let resp = self.call(req)?;
        let next = resp
            .headers()
            .get("X-Bridge-Next-Poll")
            .and_then(|h| h.to_str().ok())
            .and_then(|s| s.trim().parse::<f64>().ok())
            .map(|s| s as i64);
        if resp.status().as_u16() == 304 {
            return Ok((false, next));
        }
        let etag = resp.headers().get("ETag").and_then(|h| h.to_str().ok()).unwrap_or_default().to_string();
        let payload = resp.text()?;
        serde_json::from_str::<Value>(&payload).map_err(|e| ApiError::Other(anyhow::anyhow!("unreadable group data: {e}")))?;
        let changed = payload != cached.payload;
        let data = GroupData { etag, fetched_at: core::now_unix(), payload };
        if let Err(e) = core::write_atomic(&path, &serde_json::to_vec(&data).unwrap_or_default()) {
            self.common.warn(format!("Couldn't cache group data: {e}"));
        }
        Ok((changed, next))
    }

    /// Fetches the selected groups and rewrites `data.lua` in every game folder that has
    /// the WowUtils addon.
    fn sync_groups(&self) -> Result<(), ApiError> {
        let (selected, loot, saved_games) = {
            let c = self.cfg.lock().unwrap();
            (c.selected_groups.clone(), c.loot_history_groups.clone(), c.group_games.clone())
        };
        let live_groups = self.st.lock().unwrap().groups.clone().unwrap_or_default();
        let mut next = DEFAULT_POLL;
        // Loot history groups' data only provides their roster.
        for id in loot.iter().filter(|id| !selected.contains(id)) {
            if let (_, Some(n)) = self.fetch_group(id)? {
                next = next.min(n.max(MIN_POLL));
            }
        }
        if selected.is_empty() {
            // Nothing chosen yet: leave whatever is in the game alone.
            self.st.lock().unwrap().next_data_poll = core::now_unix() + next;
            return Ok(());
        }
        for id in &selected {
            let (_, n) = self.fetch_group(id)?;
            if let Some(n) = n {
                next = next.min(n.max(MIN_POLL));
            }
        }
        self.st.lock().unwrap().next_data_poll = core::now_unix() + next;
        let payloads_for = |ids: &[&String]| -> Vec<String> {
            ids.iter()
                .filter_map(|id| std::fs::read(Self::group_cache_path(id)).ok())
                .filter_map(|b| serde_json::from_slice::<GroupData>(&b).ok())
                .map(|g| g.payload)
                .filter(|p| serde_json::from_str::<Value>(p).is_ok())
                .collect()
        };
        let flavors: Vec<_> = self.env.flavors().into_iter().filter(|f| f.addons_dir().join(ADDON).is_dir()).collect();
        if flavors.is_empty() {
            if !selected.is_empty() {
                self.common.warn("The WowUtils addon isn't installed in any game folder, so there's nowhere for your raid data to land.");
            }
            return Ok(());
        }
        for f in flavors {
            let is_forever = core::wow::is_forever(&f);
            let Some(ids) = route_group_ids(&live_groups, &selected, &saved_games, is_forever) else {
                self.common.info(format!(
                    "{}: kept as it is until WowUtils says which of your teams play WoW Forever.",
                    f.display_name()
                ));
                continue;
            };
            let payloads = payloads_for(&ids);
            match write_data_lua(&f.addons_dir().join(DATA_ADDON), &payloads) {
                Ok(Some(rev)) => {
                    self.common.good(format!(
                        "{}: wrote raid data for {} group(s) into the game (rev {rev}). /reload in game to see it.",
                        f.display_name(),
                        payloads.len()
                    ));
                    self.common.set_reload_hint("Updated raid wishlists in game. Type /reload in game to see them.");
                }
                Ok(None) => {}
                Err(e) => self.common.error(format!("{}: couldn't write the raid data: {e}", f.display_name())),
            }
        }
        Ok(())
    }

    // ---- character data --------------------------------------------------------------

    /// Every account folder with a `wowutils.lua`, with `is_forever`.
    fn find_accounts(&self) -> Vec<(String, String, String, PathBuf, bool)> {
        let mut out = Vec::new();
        for f in self.env.flavors() {
            let is_forever = core::wow::is_forever(&f);
            for (account, sv) in f.accounts() {
                let file = sv.join(format!("{ADDON}.lua"));
                if file.is_file() {
                    out.push((format!("{}/{}", f.folder, account), f.display_name(), account, file, is_forever));
                }
            }
        }
        out
    }

    fn retail_roster_keys(&self, cfg: &Config) -> std::collections::HashSet<String> {
        let live_groups = self.st.lock().unwrap().groups.clone().unwrap_or_default();
        let mut out = std::collections::HashSet::new();
        let Some(ids) = route_group_ids(&live_groups, &cfg.selected_groups, &cfg.group_games, false) else {
            return out;
        };
        for id in ids {
            if let Some(p) = group_payload(id) {
                for (n, realm) in roster_entries(&p) {
                    out.insert(format!("{n}-{realm}"));
                }
            }
        }
        out
    }

    fn forever_ruleset_map(&self, cfg: &Config) -> BTreeMap<String, Vec<i64>> {
        let live_groups = self.st.lock().unwrap().groups.clone().unwrap_or_default();
        let mut out: BTreeMap<String, Vec<i64>> = BTreeMap::new();
        let Some(ids) = route_group_ids(&live_groups, &cfg.selected_groups, &cfg.group_games, true) else {
            return out;
        };
        for id in ids {
            let ruleset_id = live_groups
                .iter()
                .find(|g| &g.id == id)
                .and_then(|g| g.ruleset_id.as_ref())
                .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())));
            let Some(rid) = ruleset_id else { continue };
            if let Some(p) = group_payload(id) {
                for (n, realm) in roster_entries(&p) {
                    let entry = out.entry(format!("{n}-{realm}")).or_default();
                    if !entry.contains(&rid) {
                        entry.push(rid);
                    }
                }
            }
        }
        out
    }

    fn upload_characters(&self, force: bool) -> Result<(), ApiError> {
        let cfg = self.cfg.lock().unwrap().clone();
        let scope = self.st.lock().unwrap().upload_scope.clone();
        let retail_roster = self.retail_roster_keys(&cfg);
        let forever_rulesets = self.forever_ruleset_map(&cfg);
        let mut views = Vec::new();
        let mut next = DEFAULT_POLL;
        for (key, flavor, account, file, is_forever) in self.find_accounts() {
            let mut view = AccountView {
                key: key.clone(),
                flavor,
                account,
                characters: 0,
                file_time: mtime(&file),
                status: String::new(),
                sv_dir: file.parent().map(Path::to_path_buf).unwrap_or_default(),
                own_keys: Vec::new(),
                other_keys: Vec::new(),
                pending: false,
            };
            if cfg.disabled_accounts.contains(&key) {
                view.status = "not sent (turned off)".into();
                views.push(view);
                continue;
            }
            let db = match read_db(&file) {
                Ok(Some(d)) => d,
                Ok(None) => {
                    view.status = "the addon hasn't written any data yet".into();
                    views.push(view);
                    continue;
                }
                Err(e) => {
                    view.status = format!("couldn't read the addon's data: {e}");
                    self.common.warn(format!("{key}: couldn't read the addon's data: {e}"));
                    views.push(view);
                    continue;
                }
            };
            let raw_own = raw_chars(&db["ownCharacters"]);
            let raw_others = raw_chars(&db["others"]);
            view.characters = raw_own.len() + raw_others.len();
            let keys = |list: &[&Value]| -> Vec<String> {
                list.iter()
                    .filter_map(|c| char_key(c))
                    .collect()
            };
            view.own_keys = keys(&raw_own);
            view.other_keys = keys(&raw_others);
            let filter = if is_forever {
                UploadFilter::Forever(&forever_rulesets)
            } else {
                UploadFilter::Retail(&retail_roster)
            };
            let Some(body) = build_upload(&db, chrono::Utc::now(), is_forever, &filter, scope != "own") else {
                view.status = "no characters on your selected raid groups' rosters".into();
                views.push(view);
                continue;
            };
            let hash = content_hash(&body);
            if !force && cfg.sent_hashes.get(&key) == Some(&hash) {
                view.status = "sent, nothing new since".into();
                views.push(view);
                continue;
            }
            view.pending = true;
            if scope == "none" {
                view.status = "waiting, WowUtils asked for a pause".into();
                views.push(view);
                continue;
            }
            let refused = self.st.lock().unwrap().refused.get(&key).cloned();
            if !force && refused.as_ref().is_some_and(|(h, at)| h == &hash && core::now_unix() - at < REFUSED_RETRY) {
                view.status = "refused, waiting for new data from the game".into();
                views.push(view);
                continue;
            }
            let resp = self.call(
                self.http
                    .post(format!("{API_BASE}/bridge/v1/characters"))
                    .header("Content-Type", "application/json")
                    .body(serde_json::to_vec(&body).unwrap_or_default()),
            );
            match resp {
                Ok(r) => {
                    let v: Value = r.json().unwrap_or(Value::Null);
                    let n = |k: &str| v[k].as_i64().unwrap_or(0);
                    if let Some(p) = v["nextPollSeconds"].as_i64() {
                        next = next.min(p.max(MIN_POLL));
                    }
                    let mut msg = format!("Sent {} character(s) to WowUtils", n("accepted"));
                    if n("droppedOffRoster") > 0 {
                        msg += &format!(", {} weren't on a raid group's roster", n("droppedOffRoster"));
                    }
                    if n("droppedNoKey") > 0 {
                        msg += &format!(", {} couldn't be identified yet", n("droppedNoKey"));
                    }
                    self.common.good(format!("{key}: {msg}."));
                    view.status = format!("sent {}", core::fmt_time(core::now_unix()));
                    view.pending = false;
                    self.st.lock().unwrap().refused.remove(&key);
                    let mut c = self.cfg.lock().unwrap();
                    c.sent_hashes.insert(key.clone(), hash);
                    c.last_upload = core::now_unix();
                    drop(c);
                    self.save();
                }
                Err(e @ ApiError::Status(..)) => {
                    self.st.lock().unwrap().refused.insert(key.clone(), (hash, core::now_unix()));
                    view.status = format!("refused: {e}");
                    self.common.error(format!("{key}: WowUtils wouldn't take your character data ({e})."));
                }
                Err(e) => {
                    self.st.lock().unwrap().accounts = views;
                    return Err(e);
                }
            }
            views.push(view);
        }
        let mut st = self.st.lock().unwrap();
        st.accounts = views;
        st.next_upload = core::now_unix() + next;
        Ok(())
    }

    // ---- the worker --------------------------------------------------------------------

    fn refresh_addon_flavors(&self) -> Vec<(String, bool, bool)> {
        let flavors: Vec<(String, bool, bool)> = self
            .env
            .flavors()
            .into_iter()
            .map(|f| (f.display_name(), core::wow::is_forever(&f), f.addons_dir().join(ADDON).is_dir()))
            .collect();
        self.st.lock().unwrap().addon_flavors = flavors.clone();
        flavors
    }

    fn tick(&self) {
        let addon_flavors = self.refresh_addon_flavors();
        if self.token().is_none() {
            self.common.set_health(Health::Attention, core::i18n::tr("Not logged in", "Nicht angemeldet"));
            return;
        }
        let now = core::now_unix();
        let run = || -> Result<(), ApiError> {
            let (heartbeat_due, no_heartbeat) = {
                let st = self.st.lock().unwrap();
                (now >= st.next_heartbeat || st.groups.is_none(), st.no_heartbeat)
            };
            if !no_heartbeat && heartbeat_due && !self.heartbeat()? {
                self.common.info("This server has no heartbeat; falling back to polling.");
                self.st.lock().unwrap().no_heartbeat = true;
            }
            let (groups_due, data_due, upload_due, not_before) = {
                let st = self.st.lock().unwrap();
                (
                    st.no_heartbeat && (st.groups.is_none() || now >= st.next_groups_poll),
                    now >= st.next_data_poll,
                    now >= st.next_upload,
                    st.upload_not_before,
                )
            };
            if groups_due {
                self.refresh_groups()?;
            }
            if data_due || groups_due {
                self.sync_groups()?;
            }
            if core::now_unix() >= not_before && (upload_due || self.files_changed()) {
                self.upload_characters(false)?;
            }
            self.sync_loot_history(false)?;
            self.sync_forever(false)?;
            Ok(())
        };
        match run() {
            Ok(()) => {
                let (last, who, selected, saved_games, dismiss_partial) = {
                    let c = self.cfg.lock().unwrap();
                    (c.last_upload, c.battletag.clone(), c.selected_groups.clone(), c.group_games.clone(), c.dismiss_partial_addon)
                };
                let groups = self.st.lock().unwrap().groups.clone().unwrap_or_default();
                let missing_for_selected = addon_flavors.iter().any(|(_, is_forever, has)| {
                    if *has {
                        return false;
                    }
                    selected.iter().any(|id| {
                        let g = groups
                            .iter()
                            .find(|g| &g.id == id && !g.game.is_empty())
                            .map(|g| g.game.as_str())
                            .or_else(|| saved_games.get(id).map(String::as_str));
                        match g {
                            Some("forever") => *is_forever,
                            Some(_) => !*is_forever,
                            None => false,
                        }
                    })
                });
                let (h, text) = if addon_flavors.is_empty() {
                    (Health::Attention, core::i18n::tr("No WoW game folder found", "Kein WoW-Spielordner gefunden").to_string())
                } else if !addon_flavors.iter().any(|(_, _, has)| *has) {
                    (Health::Attention, core::i18n::tr("WowUtils addon missing", "WowUtils-Addon fehlt").to_string())
                } else if missing_for_selected && !dismiss_partial {
                    (
                        Health::Attention,
                        core::i18n::tr(
                            "WowUtils addon missing in some WoW versions",
                            "WowUtils-Addon fehlt in einigen WoW-Versionen",
                        )
                        .to_string(),
                    )
                } else if last > 0 {
                    let msg = if core::i18n::is_de() {
                        format!("{who} · zuletzt gesendet {}", core::ago(last))
                    } else {
                        format!("{who} · last sent {}", core::ago(last))
                    };
                    (Health::Ok, msg)
                } else {
                    let msg = if core::i18n::is_de() {
                        format!("Angemeldet als {who}")
                    } else {
                        format!("Logged in as {who}")
                    };
                    (Health::Ok, msg)
                };
                self.common.set_health(h, text);
            }
            Err(ApiError::SignedOut) => self
                .common
                .set_health(Health::Attention, core::i18n::tr("Logged out, log in again", "Abgemeldet, bitte erneut anmelden")),
            Err(ApiError::Upgrade) => {
                self.common.set_health(Health::Error, "WowUtils needs a newer app");
                self.common.error("WowUtils asks for a newer Bridge than the one this app is based on. Syncing waits for a Hearthlink update.");
                let mut st = self.st.lock().unwrap();
                st.next_heartbeat = now + 6 * 3600;
                st.next_groups_poll = now + 6 * 3600;
            }
            Err(e) => {
                self.common.warn(format!("Couldn't sync: {e}. It'll try again shortly."));
                self.common.set_health(Health::Error, format!("{e}"));
                let mut st = self.st.lock().unwrap();
                st.next_heartbeat = st.next_heartbeat.max(now + MIN_POLL);
                st.next_groups_poll = st.next_groups_poll.max(now + MIN_POLL);
                st.next_upload = st.next_upload.max(now + MIN_POLL);
            }
        }
    }

    /// Whether any addon file changed since the last read (the game saves on logout and
    /// /reload); uploads then go out right away instead of on the next poll.
    fn files_changed(&self) -> bool {
        let st = self.st.lock().unwrap();
        self.find_accounts().iter().any(|(key, _, _, file, _)| {
            let t = mtime(file);
            // Give the game a moment to finish writing.
            t + 5 < core::now_unix() && st.accounts.iter().find(|a| &a.key == key).is_none_or(|a| a.file_time != t)
        })
    }
}

impl Service for WowUtils {
    fn meta(&self) -> &'static Meta {
        &META
    }
    fn common(&self) -> &Arc<Common> {
        &self.inner.common
    }
    fn enabled(&self) -> bool {
        self.inner.cfg.lock().unwrap().enabled
    }
    fn set_enabled(&self, on: bool) {
        self.inner.cfg.lock().unwrap().enabled = on;
        self.inner.save();
        self.inner.common.wake();
    }
    fn start(&self) {
        let http = self.inner.http.clone();
        super::watch_upstream(self.inner.env.clone(), self.inner.common.clone(), &META, move || {
            let v: serde_json::Value = http.get("https://dl.wowutils.com/bridge/latest.json").send()?.error_for_status()?.json()?;
            let ver = v["version"].as_str().ok_or_else(|| anyhow::anyhow!("no version"))?.to_string();
            Ok((ver, v["notes"].as_str().or(v["releaseNotes"].as_str()).map(String::from)))
        });
        let i = self.inner.clone();
        std::thread::spawn(move || loop {
            if i.cfg.lock().unwrap().enabled {
                i.common.exclusive(|| i.tick());
            } else {
                i.common.set_health(Health::Off, "Turned off");
            }
            i.common.sleep(Duration::from_secs(20));
        });
    }
    fn action_label(&self) -> &'static str {
        core::i18n::tr("Sync now", "Jetzt synchronisieren")
    }
    fn action_icon(&self) -> &'static str {
        crate::ui::icon::SYNC
    }
    fn card_action(&self) -> super::CardAction {
        if self.inner.token().is_none() {
            super::CardAction::Open(crate::ui::icon::SIGN_IN, core::i18n::tr("Log in", "Anmelden"))
        } else if matches!(self.common().health().0, Health::Attention | Health::Error) {
            super::CardAction::Open(crate::ui::icon::ARROW_RIGHT, core::i18n::tr("Fix setup", "Einrichten"))
        } else {
            super::CardAction::Run(self.action_icon(), self.action_label())
        }
    }
    fn upload_now(&self) {
        let i = self.inner.clone();
        std::thread::spawn(move || {
            i.common.exclusive(|| {
                if let Err(e) = i
                    .upload_characters(true)
                    .and_then(|_| i.sync_groups())
                    .and_then(|_| i.sync_loot_history(true))
                    .and_then(|_| i.sync_forever(true))
                {
                    i.common.error(format!("Couldn't sync: {e}"));
                }
            });
        });
    }
    fn ui(&self, ui: &mut egui::Ui) {
        let i = &self.inner;
        let cfg = i.cfg.lock().unwrap().clone();
        let busy = i.common.is_busy();

        use core::i18n::{is_de, tr};
        let addon_flavors = i.st.lock().unwrap().addon_flavors.clone();
        if addon_flavors.is_empty() && i.env.wow_root().is_none() {
            ui.add_space(8.0);
            crate::ui::callout(
                ui,
                Health::Attention,
                tr("No WoW game folders found", "Keine WoW-Spielordner gefunden"),
                tr(
                    "Check your World of Warcraft folder in Settings so Hearthlink can sync WowUtils.",
                    "Prüfe deinen World-of-Warcraft-Ordner in den Einstellungen, damit Hearthlink WowUtils synchronisieren kann.",
                ),
                |ui| {
                    if ui.small_button(crate::ui::ib(crate::ui::icon::GEAR, tr("Open Settings", "Einstellungen öffnen"))).clicked() {
                        i.env.navigate("settings");
                    }
                },
            );
        } else if !addon_flavors.is_empty()
            && addon_flavors.iter().any(|(_, _, has)| !*has)
            && (addon_flavors.iter().all(|(_, _, has)| !*has) || !cfg.dismiss_partial_addon)
        {
            let all_missing = addon_flavors.iter().all(|(_, _, has)| !*has);
            let title = if all_missing {
                tr("WowUtils addon missing", "WowUtils-Addon fehlt")
            } else {
                tr("WowUtils addon missing in some WoW versions", "WowUtils-Addon fehlt in einigen WoW-Versionen")
            };
            let badges: Vec<(&str, bool, &str)> = addon_flavors
                .iter()
                .map(|(name, _, has)| (name.as_str(), *has, if *has { tr("installed", "installiert") } else { tr("missing", "fehlt") }))
                .collect();
            ui.add_space(8.0);
            crate::ui::callout(
                ui,
                Health::Attention,
                title,
                tr(
                    "The WowUtils addon collects your character data and receives wishlists. Install it with an addon manager:",
                    "Das WowUtils-Addon sammelt deine Charakterdaten und empfängt Wunschlisten. Installiere es über einen Addon-Manager:",
                ),
                |ui| {
                    crate::ui::flavor_badges(ui, &badges);
                    crate::ui::curseforge_link(ui, "CurseForge", 1620704, "https://www.curseforge.com/wow/addons/wowutils");
                    ui.hyperlink_to(crate::ui::ib(crate::ui::icon::EXTERNAL, "Wago"), "https://addons.wago.io/addons/wowutils");
                    if !all_missing
                        && ui
                            .small_button(crate::ui::ib(crate::ui::icon::X, tr("Dismiss", "Ausblenden")))
                            .on_hover_text(tr(
                                "Hide this notice if you only use the addon in some WoW versions.",
                                "Diesen Hinweis ausblenden, wenn du das Addon nur in bestimmten WoW-Versionen nutzt.",
                            ))
                            .clicked()
                    {
                        i.cfg.lock().unwrap().dismiss_partial_addon = true;
                        i.save();
                        i.common.wake();
                    }
                },
            );
        }

        crate::ui::section(ui, tr("Account", "Konto"), |ui| {
            let signing = i.st.lock().unwrap().signing_in.clone();
            if let Some(url) = signing {
                ui.label(tr(
                    "Waiting for you to log in on wowutils.com in your browser…",
                    "Warte auf die Anmeldung auf wowutils.com im Browser…",
                ));
                ui.horizontal(|ui| {
                    if ui.button(crate::ui::ib(crate::ui::icon::EXTERNAL, tr("Open the page again", "Seite erneut öffnen"))).clicked() {
                        let _ = open::that(&url);
                    }
                    if ui.button(crate::ui::ib(crate::ui::icon::COPY, tr("Copy link", "Link kopieren"))).clicked() {
                        ui.ctx().copy_text(url.clone());
                    }
                    if ui.button(crate::ui::ib(crate::ui::icon::X, tr("Cancel", "Abbrechen"))).clicked() {
                        i.st.lock().unwrap().signing_in = None;
                    }
                });
            } else if cfg.token.is_empty() {
                ui.label(tr(
                    "Log in to link this PC to your WowUtils account.",
                    "Melde dich an, um diesen PC mit deinem WowUtils-Konto zu verknüpfen.",
                ));
                if crate::ui::primary(ui, !busy, crate::ui::icon::SIGN_IN, tr("Log in to WowUtils", "Bei WowUtils anmelden")).clicked() {
                    let i = i.clone();
                    std::thread::spawn(move || i.sign_in());
                }
            } else {
                ui.horizontal(|ui| {
                    ui.label(if is_de() {
                        format!("Angemeldet als {}", cfg.battletag)
                    } else {
                        format!("Logged in as {}", cfg.battletag)
                    });
                    if crate::ui::confirm_button(
                        ui,
                        "wu-logout",
                        true,
                        crate::ui::icon::SIGN_OUT,
                        tr("Log out", "Abmelden"),
                        tr("Confirm log out", "Abmelden bestätigen"),
                        None,
                    ) {
                        let i = i.clone();
                        std::thread::spawn(move || i.sign_out());
                    }
                });
            }
        });

        if cfg.token.is_empty() {
            return;
        }

        crate::ui::section(ui, tr("Raid groups", "Raidgruppen"), |ui| {
            crate::ui::hint(
                ui,
                tr(
                    "Wishlists and droptimizers of the ticked groups go into the game.",
                    "Wunschlisten und Droptimizer der ausgewählten Gruppen werden ins Spiel geschrieben.",
                ),
            );
            let groups = i.st.lock().unwrap().groups.clone();
            match groups {
                None => {
                    ui.label(tr("Loading your raid groups…", "Lade deine Raidgruppen…"));
                }
                Some(g) if g.is_empty() => {
                    ui.label(tr(
                        "No raid groups yet. Join or create one on WowUtils, then refresh.",
                        "Noch keine Raidgruppen. Tritt auf WowUtils einer bei oder erstelle eine und aktualisiere dann.",
                    ));
                }
                Some(g) => {
                    let mut c = cfg.clone();
                    for group in &g {
                        let mut on = c.selected_groups.contains(&group.id);
                        let base_name = if group.name.is_empty() { group.id.clone() } else { group.name.clone() };
                        let name = if group.game == "forever" {
                            format!("{base_name} (WoW Forever)")
                        } else {
                            base_name
                        };
                        if ui.checkbox(&mut on, name).changed() {
                            if on {
                                c.selected_groups.push(group.id.clone());
                            } else {
                                c.selected_groups.retain(|x| x != &group.id);
                            }
                        }
                    }
                    if c.selected_groups != cfg.selected_groups {
                        i.cfg.lock().unwrap().selected_groups = c.selected_groups;
                        i.save();
                        i.st.lock().unwrap().next_data_poll = 0;
                        i.common.wake();
                    }
                }
            }
            if ui.add_enabled(!busy, egui::Button::new(crate::ui::ib(crate::ui::icon::SYNC, tr("Refresh", "Aktualisieren")))).clicked() {
                let mut st = i.st.lock().unwrap();
                st.next_groups_poll = 0;
                st.next_data_poll = 0;
                drop(st);
                i.common.wake();
            }
        });

        crate::ui::section(ui, tr("Character data", "Charakterdaten"), |ui| {
            let accounts = i.st.lock().unwrap().accounts.clone();
            let mut c = cfg.clone();
            if accounts.is_empty() {
                ui.label(
                    egui::RichText::new(tr(
                        "No addon data yet. Play with the addon, then log out or /reload.",
                        "Noch keine Addon-Daten. Spiele mit dem Addon und logge dich aus oder nutze /reload.",
                    ))
                    .color(egui::Color32::from_rgb(0x8B, 0x90, 0x99)),
                );
            } else {
                let cols = [
                    crate::ui::TableCol { label: tr("Send", "Senden"), weight: 0.7, right_align: false },
                    crate::ui::TableCol { label: tr("Account", "Account"), weight: 2.6, right_align: false },
                    crate::ui::TableCol { label: tr("Chars", "Chars"), weight: 0.8, right_align: true },
                    crate::ui::TableCol { label: tr("Status", "Status"), weight: 3.0, right_align: false },
                ];
                crate::ui::full_width_table(ui, &cols, &accounts, |ui, ci, a| match ci {
                    0 => {
                        let mut on = !c.disabled_accounts.contains(&a.key);
                        if ui.checkbox(&mut on, "").changed() {
                            if on {
                                c.disabled_accounts.retain(|x| x != &a.key);
                            } else {
                                c.disabled_accounts.push(a.key.clone());
                            }
                        }
                    }
                    1 => {
                        ui.add(egui::Label::new(format!("{} · {}", a.flavor, a.account)).truncate());
                    }
                    2 => {
                        ui.label(egui::RichText::new(a.characters.to_string()).monospace());
                    }
                    _ => {
                        ui.add(egui::Label::new(&a.status).truncate()).on_hover_text(&a.status);
                    }
                });
            }
            if c.disabled_accounts != cfg.disabled_accounts {
                i.cfg.lock().unwrap().disabled_accounts = c.disabled_accounts;
                i.save();
                i.st.lock().unwrap().next_upload = 0;
                i.common.wake();
            }
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                if crate::ui::primary(ui, !busy, crate::ui::icon::UPLOAD, tr("Sync now", "Jetzt synchronisieren")).clicked() {
                    self.upload_now();
                }
                if cfg.last_upload > 0 {
                    ui.weak(if is_de() {
                        format!("Zuletzt gesendet {}", core::ago(cfg.last_upload))
                    } else {
                        format!("Last sent {}", core::ago(cfg.last_upload))
                    });
                }
            });
        });

        crate::ui::section(ui, tr("Loot history (RCLootCouncil)", "Loot-Historie (RCLootCouncil)"), |ui| {
            let (groups, loot) = {
                let st = i.st.lock().unwrap();
                (st.groups.clone().unwrap_or_default(), st.loot.clone())
            };
            let open: Vec<&Group> = groups
                .iter()
                .filter(|g| g.can_import_loot_history && g.game != "forever")
                .collect();
            if open.is_empty() {
                crate::ui::hint(
                    ui,
                    tr(
                        "None of your groups takes loot history yet. A group admin turns it on at wowutils.com.",
                        "Keine deiner Gruppen nimmt derzeit Loot-Historie entgegen. Ein Admin kann dies auf wowutils.com aktivieren.",
                    ),
                );
                return;
            }
            crate::ui::hint(
                ui,
                tr(
                    "RCLootCouncil awards go to the ticked groups' loot history. Deleted awards go to the admins for review.",
                    "RCLootCouncil-Vergaben gehen an die ausgewählten Gruppen. Gelöschte Vergaben werden den Admins zur Prüfung gemeldet.",
                ),
            );
            let mut c = cfg.clone();
            for g in &open {
                let name = if g.name.is_empty() { g.id.clone() } else { g.name.clone() };
                let mut on = c.loot_history_groups.contains(&g.id);
                ui.horizontal_wrapped(|ui| {
                    if ui.checkbox(&mut on, &name).changed() {
                        if on {
                            c.loot_history_groups.push(g.id.clone());
                            i.common.info(format!("Now sending RCLootCouncil awards to {name}'s loot history."));
                        } else {
                            c.loot_history_groups.retain(|x| x != &g.id);
                            i.common.info(format!("Stopped sending RCLootCouncil awards to {name}'s loot history."));
                        }
                    }
                    if on {
                        if let Some(s) = loot.get(&g.id).filter(|s| !s.status.is_empty()) {
                            ui.weak(&s.status);
                        }
                    }
                });
            }
            if c.loot_history_groups != cfg.loot_history_groups {
                i.cfg.lock().unwrap().loot_history_groups = c.loot_history_groups;
                i.save();
                let mut st = i.st.lock().unwrap();
                st.loot.clear();
                st.next_heartbeat = 0;
                drop(st);
                i.common.wake();
            }
        });

        if addon_flavors.iter().any(|(_, is_forever, _)| *is_forever) {
            let (loot_status, awards_status) = {
                let st = i.st.lock().unwrap();
                (st.forever_loot_status.clone(), st.forever_awards_status.clone())
            };
            crate::ui::section(ui, "WoW Forever", |ui| {
                ui.label(format!(
                    "Loot windows: {}",
                    if loot_status.is_empty() { "Waiting for first sync" } else { &loot_status }
                ));
                ui.label(format!(
                    "Loot awards: {}",
                    if awards_status.is_empty() { "Waiting for first sync" } else { &awards_status }
                ));
            });
        }
    }
}

// ---- helpers -----------------------------------------------------------------------------

fn running_game_tags(running: &[core::wow::RunningGame], flavors: &[core::wow::Flavor]) -> Vec<&'static str> {
    let mut retail = false;
    let mut forever = false;
    for r in running {
        let is_forever = match r.folder.as_deref() {
            Some(folder) => {
                folder.to_ascii_lowercase().contains("forever")
                    || flavors
                        .iter()
                        .find(|f| f.folder.eq_ignore_ascii_case(folder))
                        .is_some_and(core::wow::is_forever)
            }
            None => false,
        };
        if is_forever {
            forever = true;
        } else {
            retail = true;
        }
    }
    let mut out = Vec::new();
    if retail {
        out.push("retail");
    }
    if forever {
        out.push("forever");
    }
    out
}

fn route_group_ids<'a>(
    groups: &'a [Group],
    selected: &'a [String],
    saved_games: &BTreeMap<String, String>,
    is_forever: bool,
) -> Option<Vec<&'a String>> {
    let game_of = |id: &str| -> Option<&str> {
        groups
            .iter()
            .find(|g| g.id == id && !g.game.is_empty())
            .map(|g| g.game.as_str())
            .or_else(|| saved_games.get(id).map(String::as_str).filter(|s| !s.is_empty()))
    };
    if is_forever {
        if selected.iter().all(|id| game_of(id).is_none()) {
            return None;
        }
        Some(selected.iter().filter(|id| game_of(id) == Some("forever")).collect())
    } else {
        Some(selected.iter().filter(|id| game_of(id) != Some("forever")).collect())
    }
}

/// `selectedGroupIds` and `lootHistoryGroupIds` from a WowUtils Bridge running in a Wine prefix.
fn bridge_selected_groups() -> (Vec<String>, Vec<String>) {
    let configs: Vec<Value> = core::wine::prefixes_with("users")
        .iter()
        .flat_map(|p| core::wine::user_profiles(p))
        .filter_map(|u| std::fs::read(u.join("AppData/Local/WowUtilsBridge/config.json")).ok())
        .filter_map(|b| serde_json::from_slice::<Value>(&b).ok())
        .collect();
    let ids = |key: &str| -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for id in configs.iter().flat_map(|v| v[key].as_array().cloned().unwrap_or_default()) {
            if let Some(id) = id.as_str().filter(|id| !out.iter().any(|x| x == id)) {
                out.push(id.to_string());
            }
        }
        out
    };
    (ids("selectedGroupIds"), ids("lootHistoryGroupIds"))
}

/// The Bridge's key for a game account: SHA-256 of its SavedVariables path, lowercase and
/// with forward slashes, first 16 hex digits.
fn account_key(sv_dir: &Path) -> String {
    let p = sv_dir.to_string_lossy().replace('\\', "/");
    core::sha256_hex(p.trim_end_matches('/').to_lowercase().as_bytes())[..16].to_string()
}

/// A group's data as last fetched (`/bridge/v1/groups/{id}/loot`).
fn group_payload(id: &str) -> Option<Value> {
    let cached: GroupData = serde_json::from_slice(&std::fs::read(Inner::group_cache_path(id)).ok()?).ok()?;
    serde_json::from_str(&cached.payload).ok()
}

/// The data version (ETag) of a group's cached data.
fn group_version(id: &str) -> Option<String> {
    let cached: GroupData = serde_json::from_slice(&std::fs::read(Inner::group_cache_path(id)).ok()?).ok()?;
    (!cached.etag.is_empty() && !cached.payload.is_empty()).then_some(cached.etag)
}

/// Characters on a group's roster as (lowercase name, realm id), from the group data's
/// character list and its sync list.
fn roster_entries(payload: &Value) -> Vec<(String, i64)> {
    let mut out = Vec::new();
    let chars = payload["characters"].as_array().into_iter().flatten();
    let synced = payload["syncList"]["characters"].as_array().into_iter().flatten();
    for c in chars.chain(synced) {
        let name = c["characterName"].as_str().or(c["name"].as_str()).unwrap_or_default().trim().to_lowercase();
        if !name.is_empty() {
            out.push((name, c["realmId"].as_i64().unwrap_or_default()));
        }
    }
    out.sort();
    out.dedup();
    out
}

fn mtime(p: &Path) -> i64 {
    std::fs::metadata(p)
        .and_then(|m| m.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64)
}

/// Hash of what would be sent, without the time it was collected.
fn content_hash(body: &Value) -> String {
    let mut b = body.clone();
    if let Some(o) = b.as_object_mut() {
        o.remove("collectedAt");
    }
    core::sha256_hex(&serde_json::to_vec(&b).unwrap_or_default())[..12].to_string()
}

enum UploadFilter<'a> {
    Retail(&'a std::collections::HashSet<String>),
    Forever(&'a BTreeMap<String, Vec<i64>>),
    #[cfg(test)]
    Unfiltered,
}

fn raw_chars(v: &Value) -> Vec<&Value> {
    match v {
        Value::Object(m) => m.values().filter(|c| c.is_object()).collect(),
        Value::Array(a) => a.iter().filter(|c| c.is_object()).collect(),
        _ => Vec::new(),
    }
}

fn char_key(c: &Value) -> Option<String> {
    c["droptimizerKey"].as_str().map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty())
}

/// Reads `WowUtilsDB` from `wowutils.lua` as JSON. `Ok(None)` when the addon hasn't written
/// its data yet.
fn read_db(file: &Path) -> anyhow::Result<Option<Value>> {
    let src = std::fs::read(file)?;
    let Some(db) = lua::read_global(&src, "WowUtilsDB").map_err(|e| anyhow::anyhow!("{e}"))? else {
        return Ok(None);
    };
    Ok(Some(lua::to_json(&db)))
}

fn build_upload(
    db: &Value,
    now: chrono::DateTime<chrono::Utc>,
    is_forever: bool,
    filter: &UploadFilter<'_>,
    include_others: bool,
) -> Option<Value> {
    let raw_own = raw_chars(&db["ownCharacters"]);
    let raw_others = raw_chars(&db["others"]);
    let region = db["lastCharacter"]["region"]
        .as_i64()
        .or_else(|| raw_own.iter().chain(&raw_others).find_map(|c| c["region"].as_i64()))
        .filter(|r| (1..=5).contains(r))?;
    let map_list = |list: &[&Value]| -> Vec<Value> {
        list.iter()
            .filter_map(|c| match filter {
                UploadFilter::Retail(roster) => {
                    let key = char_key(c)?;
                    roster.contains(&key).then(|| character(c, None))
                }
                UploadFilter::Forever(rulesets) => {
                    let key = char_key(c)?;
                    let ids = rulesets.get(&key)?;
                    (ids.len() == 1).then(|| character(c, Some(ids[0])))
                }
                #[cfg(test)]
                UploadFilter::Unfiltered => Some(character(c, None)),
            })
            .collect()
    };
    let own = map_list(&raw_own);
    let others = if include_others { map_list(&raw_others) } else { Vec::new() };
    if own.is_empty() && others.is_empty() {
        return None;
    }
    // The API rejects nulls ("expected string, received null"): absent fields are left out.
    let mut body = json!({
        "schemaVersion": UPLOAD_SCHEMA,
        "game": if is_forever { "forever" } else { "retail" },
        "collectedAt": now.timestamp(),
        "region": region,
        "lastSeenWeeklyReset": db["lastSeenWeeklyReset"],
        "ownCharacters": own,
        "others": others,
    });
    strip_nulls(&mut body);
    Some(body)
}

fn strip_nulls(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.retain(|_, x| !x.is_null());
            m.values_mut().for_each(strip_nulls);
        }
        Value::Array(a) => {
            a.retain(|x| !x.is_null());
            a.iter_mut().for_each(strip_nulls);
        }
        _ => {}
    }
}

/// A Lua table that may have come out as an array (keys 1..n) as an object.
fn as_object(v: &Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m.iter().filter(|(_, x)| !x.is_null()).map(|(k, x)| (k.clone(), x.clone())).collect(),
        Value::Array(a) => {
            a.iter().enumerate().filter(|(_, x)| !x.is_null()).map(|(i, x)| ((i + 1).to_string(), x.clone())).collect()
        }
        _ => Map::new(),
    }
}

fn as_list(v: &Value) -> Vec<Value> {
    match v {
        Value::Array(a) => a.clone(),
        Value::Object(m) => {
            let mut e: Vec<(i64, Value)> = m.iter().filter_map(|(k, v)| k.parse().ok().map(|k| (k, v.clone()))).collect();
            e.sort_by_key(|x| x.0);
            e.into_iter().map(|x| x.1).collect()
        }
        _ => Vec::new(),
    }
}

fn pick(src: &Value, keys: &[&str]) -> Value {
    Value::Object(keys.iter().map(|k| (k.to_string(), src.get(*k).cloned().unwrap_or(Value::Null))).collect())
}

/// Normalizes a `wowutils` `itemCache2` item string to `"itemId"` or `"itemId:bonus1:..."`.
fn normalize_item_cache_entry(raw: &str) -> Option<String> {
    if raw.is_empty() || raw.starts_with('W') {
        return None;
    }
    let parts: Vec<&str> = raw.split(':').collect();
    let is_pos_i32 = |s: &str| s.parse::<i32>().is_ok_and(|n| n > 0);
    if !is_pos_i32(parts[0]) {
        return None;
    }
    if parts.len() <= 12 || parts[12].is_empty() {
        return Some(parts[0].to_string());
    }
    let count: i32 = parts[12].parse().ok()?;
    if !(0..=32).contains(&count) {
        return None;
    }
    let end = 13 + count as usize;
    if parts.len() < end {
        return None;
    }
    let bonuses = &parts[13..end];
    if !bonuses.iter().all(|b| is_pos_i32(b)) {
        return None;
    }
    if bonuses.is_empty() {
        return Some(parts[0].to_string());
    }
    Some(format!("{}:{}", parts[0], bonuses.join(":")))
}

/// Maps `c["itemCache2"]` (`e`, `bg`, `bk`) into the v2 upload's `items` (`worn`, `bags`, `bank`).
fn parse_item_cache2(c: &Value) -> Option<Value> {
    let cache = c.get("itemCache2")?.as_object()?;
    let is_table = |v: &Value| v.is_object() || v.is_array();
    let mut out = Map::new();
    if let Some(e) = cache.get("e").filter(|v| is_table(v)) {
        let worn: Map<String, Value> = as_object(e)
            .into_iter()
            .filter_map(|(slot, v)| normalize_item_cache_entry(v.as_str()?).map(|s| (slot, Value::String(s))))
            .collect();
        out.insert("worn".into(), Value::Object(worn));
    }
    for (src_key, dst_key) in [("bg", "bags"), ("bk", "bank")] {
        if let Some(t) = cache.get(src_key).filter(|v| is_table(v)) {
            let list: Vec<Value> = as_list(t)
                .into_iter()
                .filter_map(|v| normalize_item_cache_entry(v.as_str()?).map(Value::String))
                .collect();
            out.insert(dst_key.into(), Value::Array(list));
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

/// One character the way the Bridge sends it: the addon's record with a fixed set of
/// fields; the addon's own bookkeeping (`extra`, slugs, raw `itemCache`) stays home.
fn character(c: &Value, ruleset_id: Option<i64>) -> Value {
    let mut out = Map::new();
    for k in [
        "guid", "name", "class", "region", "droptimizerKey", "guildSlug", "lastUpdate", "lastUpdateReceived",
        "lastLogout", "lastWeeklyReset", "currencyUpdated", "watermarksUpdated", "craftingItems",
        "craftingItemsUpdated", "questsUpdated", "vaultDataLastUpdate", "bonusCoinUsageUpdated", "weeklyRewards",
        "weeklyRewardsUpdate", "lockouts", "lockoutsUpdated", "dungeonsDone", "dungeonsUpdated", "addonVersion",
    ] {
        out.insert(k.into(), c.get(k).cloned().unwrap_or(Value::Null));
    }
    if let Some(rid) = ruleset_id {
        out.insert("rulesetId".into(), json!(rid));
    }
    let dict = |k: &str| c.get(k).filter(|v| !v.is_null()).map(|v| Value::Object(as_object(v)));
    out.insert("watermarks".into(), dict("watermarks").unwrap_or(Value::Null));
    for k in ["weeklyRewards", "dungeonsDone"] {
        if let Some(v) = dict(k) {
            out.insert(k.into(), v);
        }
    }
    out.insert(
        "currency".into(),
        c.get("currency").filter(|v| !v.is_null()).map_or(Value::Null, |v| {
            Value::Object(as_object(v).into_iter().map(|(k, x)| (k, pick(&x, &["current", "totalEarned"]))).collect())
        }),
    );
    out.insert(
        "quests".into(),
        c.get("quests").filter(|v| !v.is_null()).map_or(Value::Null, |v| {
            Value::Object(
                as_object(v).into_iter().map(|(k, x)| (k, pick(&x, &["completed", "completedWarbound", "isWeeklyQuest"]))).collect(),
            )
        }),
    );
    out.insert(
        "vaultData".into(),
        Value::Array(
            c.get("vaultData")
                .map(as_list)
                .unwrap_or_default()
                .iter()
                .map(|x| {
                    pick(
                        x,
                        &["itemId", "itemLevel", "itemLink", "itemLocationId", "itemClassId", "itemSubClassId", "tertiary", "claimID", "picked"],
                    )
                })
                .collect(),
        ),
    );
    out.insert(
        "bonusCoinUsage".into(),
        c.get("bonusCoinUsage").filter(|v| !v.is_null()).map_or(Value::Null, |v| {
            Value::Array(
                as_list(v)
                    .iter()
                    .map(|x| pick(x, &["difId", "itemLink", "encounterId", "receiveTime", "specId", "season", "instanceId"]))
                    .collect(),
            )
        }),
    );
    if let Some(items) = parse_item_cache2(c) {
        out.insert("items".into(), items);
    }
    out.insert("itemsUpdated".into(), c.get("itemCacheUpdated").cloned().unwrap_or(Value::Null));
    Value::Object(out)
}

/// A JSON value as a Lua literal the way the Bridge writes it: `["key"]=value`, arrays
/// as plain lists, nulls left out.
fn lua_value(v: &Value, out: &mut String) {
    match v {
        Value::Null => out.push_str("nil"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => out.push_str(&n.to_string()),
        Value::String(s) => out.push_str(&lua::quote(s)),
        Value::Array(a) => {
            out.push('{');
            let mut first = true;
            for x in a.iter().filter(|x| !x.is_null()) {
                if !first {
                    out.push(',');
                }
                first = false;
                lua_value(x, out);
            }
            out.push('}');
        }
        Value::Object(m) => {
            out.push('{');
            let mut first = true;
            for (k, x) in m.iter().filter(|(_, x)| !x.is_null()) {
                if !first {
                    out.push(',');
                }
                first = false;
                out.push('[');
                out.push_str(&lua::quote(k));
                out.push_str("]=");
                lua_value(x, out);
            }
            out.push('}');
        }
    }
}

/// The `rev=` of an existing data.lua the Bridge (or this app) wrote, and its hash.
fn existing_data(path: &Path) -> Option<(i64, String)> {
    let head: String = std::fs::read_to_string(path).ok()?.lines().take(2).collect::<Vec<_>>().join("\n");
    if !head.contains(GENERATED_MARK) {
        return None;
    }
    let field = |name: &str| head.split_whitespace().find_map(|w| w.strip_prefix(name)).map(String::from);
    Some((field("rev=")?.parse().ok()?, field("hash=").unwrap_or_default()))
}

/// Reads `## Interface:` from the sibling `wowutils/wowutils.toc`, falling back to `120007`.
fn read_wowutils_interface(addons_dir: &Path) -> String {
    static RE: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let re = RE.get_or_init(|| {
        regex::Regex::new(r"(?i)^##\s*Interface\s*:\s*(\d{5,6}(?:\s*,\s*\d{5,6})*)\s*$").unwrap()
    });
    let Ok(text) = std::fs::read_to_string(addons_dir.join(ADDON).join("wowutils.toc")) else {
        return DEFAULT_INTERFACE.to_string();
    };
    text.lines()
        .find_map(|line| re.captures(line.trim_end_matches('\r')).map(|c| c[1].to_string()))
        .unwrap_or_else(|| DEFAULT_INTERFACE.to_string())
}

/// Writes `wowutils_data/data.lua` (and the addon's two other files when missing) from
/// the groups' payloads as the site sent them. Returns the new revision, or `None` when
/// the content was already there.
fn write_data_lua(dir: &Path, payloads: &[String]) -> anyhow::Result<Option<i64>> {
    let data = dir.join("data.lua");
    // Like the Bridge: the hash covers the payloads' JSON text as received.
    let hash = core::sha256_hex(format!("[{}]", payloads.join(",")).as_bytes())[..12].to_string();
    let existing = existing_data(&data);
    if data.exists() && existing.is_none() {
        let len = std::fs::metadata(&data).map(|m| m.len()).unwrap_or(0);
        if len > 200 {
            anyhow::bail!("{} wasn't written by the WowUtils Bridge or this app; leaving it alone", data.display());
        }
    }
    if existing.as_ref().is_some_and(|(_, h)| h == &hash) {
        return Ok(None);
    }
    std::fs::create_dir_all(dir)?;
    let iface = dir.parent().map(read_wowutils_interface).unwrap_or_else(|| DEFAULT_INTERFACE.to_string());
    let toc = format!("## Interface: {iface}\n{DATA_TOC_BODY}");
    for (name, content) in [("wowutils_data.toc", toc.as_str()), ("core.lua", DATA_CORE)] {
        let p = dir.join(name);
        if !p.exists() {
            std::fs::write(&p, content)?;
        }
    }
    let rev = existing.map_or(1, |(r, _)| r + 1);
    let now = chrono::Utc::now();
    let parsed = payloads.iter().map(|p| serde_json::from_str(p)).collect::<Result<Vec<Value>, _>>()?;
    let mut body = String::new();
    lua_value(&Value::Array(parsed), &mut body);
    let text = format!(
        "local addon_name, ns = ...\n{GENERATED_MARK} rev={rev} hash={hash} written={}\nns.data = {{[\"schemaVersion\"]={DATA_SCHEMA},[\"rev\"]={rev},[\"writtenAt\"]={},[\"groups\"]={body}}}\n",
        now.to_rfc3339_opts(chrono::SecondsFormat::Micros, false),
        now.timestamp()
    );
    core::write_atomic(&data, text.as_bytes())?;
    Ok(Some(rev))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn running_games_tags() {
        let f_retail = core::wow::Flavor { folder: "_retail_".into(), path: PathBuf::from("/nowhere/_retail_") };
        let f_forever = core::wow::Flavor { folder: "_forever_".into(), path: PathBuf::from("/nowhere/_forever_") };
        let flavors = [f_retail, f_forever];
        assert_eq!(running_game_tags(&[], &flavors), Vec::<&str>::new());
        assert_eq!(
            running_game_tags(&[core::wow::RunningGame { folder: Some("_retail_".into()) }], &flavors),
            vec!["retail"]
        );
        assert_eq!(
            running_game_tags(&[core::wow::RunningGame { folder: Some("_forever_".into()) }], &flavors),
            vec!["forever"]
        );
        assert_eq!(
            running_game_tags(
                &[
                    core::wow::RunningGame { folder: Some("_forever_".into()) },
                    core::wow::RunningGame { folder: Some("_retail_".into()) },
                ],
                &flavors
            ),
            vec!["retail", "forever"]
        );
    }

    #[test]
    fn group_routing_by_game() {
        let selected = vec!["g1".to_string(), "g2".to_string()];
        let empty_saved = BTreeMap::new();
        // When no game is known yet, Forever leaves existing data.lua untouched.
        assert_eq!(route_group_ids(&[], &selected, &empty_saved, true), None);
        assert_eq!(route_group_ids(&[], &selected, &empty_saved, false), Some(vec![&selected[0], &selected[1]]));

        let groups = vec![
            Group { id: "g1".into(), game: "retail".into(), ..Default::default() },
            Group { id: "g2".into(), game: "forever".into(), ..Default::default() },
        ];
        assert_eq!(route_group_ids(&groups, &selected, &empty_saved, false), Some(vec![&selected[0]]));
        assert_eq!(route_group_ids(&groups, &selected, &empty_saved, true), Some(vec![&selected[1]]));

        // Falls back to saved group games when live list isn't loaded yet.
        let mut saved = BTreeMap::new();
        saved.insert("g2".into(), "forever".into());
        assert_eq!(route_group_ids(&[], &selected, &saved, true), Some(vec![&selected[1]]));
        assert_eq!(route_group_ids(&[], &selected, &saved, false), Some(vec![&selected[0]]));
    }

    #[test]
    fn lua_like_the_bridge() {
        let v = json!({"a": 1, "b": null, "c": ["x", null, true], "d": {"k\"": 1.5}});
        let mut s = String::new();
        lua_value(&v, &mut s);
        assert_eq!(s, r#"{["a"]=1,["c"]={"x",true},["d"]={["k\""]=1.5}}"#);
    }

    #[test]
    fn character_shape() {
        let c = json!({
            "guid": "Player-1", "name": "A", "class": "ROGUE", "region": 3, "items": [1], "extra": [],
            "quests": {"96441": {"completed": true, "completedWarbound": true}},
            "vaultData": [{"itemId": 1, "claimID": 2, "picked": false, "foo": 1}],
            "watermarks": [5, 6],
            "itemCache2": {
                "e": {"1": "12345::::::::80::::2:100:200:", "2": "W999"},
                "bg": {"2": "22222::::::::80::::0:", "1": "11111"},
                "bk": ["33333::::::::80::::1:42:"]
            },
            "itemCacheUpdated": 1700000000
        });
        let o = character(&c, None);
        assert!(o.get("extra").is_none());
        assert!(o.get("rulesetId").is_none());
        assert_eq!(o["quests"]["96441"]["isWeeklyQuest"], Value::Null);
        assert_eq!(o["vaultData"][0]["claimID"], 2);
        assert!(o["vaultData"][0].get("foo").is_none());
        assert_eq!(o["watermarks"]["2"], 6);
        assert_eq!(o["lastLogout"], Value::Null);
        assert_eq!(o["items"]["worn"], json!({"1": "12345:100:200"}));
        assert_eq!(o["items"]["bags"], json!(["11111", "22222"]));
        assert_eq!(o["items"]["bank"], json!(["33333:42"]));
        assert_eq!(o["itemsUpdated"], 1700000000);
    }

    #[test]
    fn item_cache2_normalization() {
        assert_eq!(normalize_item_cache_entry("12345"), Some("12345".into()));
        assert_eq!(normalize_item_cache_entry("12345::::::::80::::"), Some("12345".into()));
        assert_eq!(normalize_item_cache_entry("12345::::::::80::::0:"), Some("12345".into()));
        assert_eq!(normalize_item_cache_entry("12345::::::::80::::2:10:20:extra"), Some("12345:10:20".into()));
        assert_eq!(normalize_item_cache_entry(""), None);
        assert_eq!(normalize_item_cache_entry("W12345"), None);
        assert_eq!(normalize_item_cache_entry("0"), None);
        assert_eq!(normalize_item_cache_entry("-1"), None);
        // > 32 bonus IDs rejected
        let too_many = format!("12345::::::::80::::33:{}", vec!["1"; 33].join(":"));
        assert_eq!(normalize_item_cache_entry(&too_many), None);
        // Truncated bonus list rejected
        assert_eq!(normalize_item_cache_entry("12345::::::::80::::2:10"), None);
        // Non-numeric / non-positive bonus ID rejected
        assert_eq!(normalize_item_cache_entry("12345::::::::80::::1:abc"), None);
        assert_eq!(normalize_item_cache_entry("12345::::::::80::::1:0"), None);
        // Absent itemCache2 -> None
        assert_eq!(parse_item_cache2(&json!({"name": "A"})), None);
    }

    #[test]
    fn upload_v2_retail_and_forever() {
        let now = chrono::Utc::now();
        let db = json!({
            "lastCharacter": {"region": 3},
            "ownCharacters": {
                "a": {"name": "Alice", "region": 3, "droptimizerKey": "Alice-100"},
                "b": {"name": "Bob", "region": 3, "droptimizerKey": "Bob-100"},
                "c": {"name": "Carol", "region": 3, "droptimizerKey": "Carol-100"},
            },
            "others": {
                "d": {"name": "Dave", "region": 3, "droptimizerKey": "Alice-100"},
            }
        });

        let mut roster = std::collections::HashSet::new();
        roster.insert("alice-100".to_string());
        let retail = build_upload(&db, now, false, &UploadFilter::Retail(&roster), true).unwrap();
        assert_eq!(retail["schemaVersion"], 2);
        assert_eq!(retail["game"], "retail");
        assert_eq!(retail["ownCharacters"].as_array().unwrap().len(), 1);
        assert_eq!(retail["ownCharacters"][0]["name"], "Alice");
        assert!(retail["ownCharacters"][0].get("rulesetId").is_none());
        assert_eq!(retail["others"].as_array().unwrap().len(), 1);

        let retail_own_only = build_upload(&db, now, false, &UploadFilter::Retail(&roster), false).unwrap();
        assert_eq!(retail_own_only["others"].as_array().unwrap().len(), 0);

        let mut rulesets = BTreeMap::new();
        rulesets.insert("alice-100".to_string(), vec![7]);
        rulesets.insert("bob-100".to_string(), vec![7, 8]); // ambiguous -> skipped
        let forever = build_upload(&db, now, true, &UploadFilter::Forever(&rulesets), false).unwrap();
        assert_eq!(forever["schemaVersion"], 2);
        assert_eq!(forever["game"], "forever");
        let own = forever["ownCharacters"].as_array().unwrap();
        assert_eq!(own.len(), 1);
        assert_eq!(own[0]["name"], "Alice");
        assert_eq!(own[0]["rulesetId"], 7);

        let bad_region = json!({
            "lastCharacter": {"region": 9},
            "ownCharacters": {"a": {"name": "Alice", "region": 9, "droptimizerKey": "Alice-100"}}
        });
        assert!(build_upload(&bad_region, now, false, &UploadFilter::Retail(&roster), true).is_none());
    }

    #[test]
    fn data_toc_reads_sibling_wowutils_interface() {
        let tmp = tempfile::tempdir().unwrap();
        let addons = tmp.path();
        let data_dir = addons.join(DATA_ADDON);
        let wowutils_dir = addons.join(ADDON);
        std::fs::create_dir_all(&wowutils_dir).unwrap();
        std::fs::write(wowutils_dir.join("wowutils.toc"), "## Title: wowutils\r\n## Interface: 120100, 120007\r\n").unwrap();
        assert_eq!(read_wowutils_interface(addons), "120100, 120007");
        write_data_lua(&data_dir, &["{\"id\":\"g1\"}".into()]).unwrap();
        let toc = std::fs::read_to_string(data_dir.join("wowutils_data.toc")).unwrap();
        assert!(toc.starts_with("## Interface: 120100, 120007\n"));

        let tmp2 = tempfile::tempdir().unwrap();
        assert_eq!(read_wowutils_interface(tmp2.path()), "120007");
    }

    /// One worker round against the real site with the real config (as the app would do).
    /// `cargo test -- --ignored live_tick --nocapture`
    #[test]
    #[ignore]
    fn live_tick() {
        let w = WowUtils::new(core::Env::load());
        w.inner.tick();
        let st = w.inner.st.lock().unwrap();
        eprintln!("health: {:?}", w.inner.common.health());
        eprintln!("no_heartbeat={} next_heartbeat_in={}s scope={} groups={:?}", st.no_heartbeat,
            st.next_heartbeat - core::now_unix(), st.upload_scope,
            st.groups.as_ref().map(|g| g.iter().map(|g| (&g.name, g.changed, &g.role, g.can_import_loot_history)).collect::<Vec<_>>()));
        for a in &st.accounts {
            eprintln!("{} {} chars={} own_keys={} pending={} key={}", a.key, a.status, a.characters, a.own_keys.len(), a.pending, account_key(&a.sv_dir));
        }
        for l in w.inner.common.log.lock().unwrap().iter().rev() {
            eprintln!("log {:?}: {}", l.level, l.text);
        }
    }

    /// Loot history for one group, enabled in memory only (`WU_LH_GROUP=<id>`). With an
    /// empty roster on the site nothing is sent. `cargo test -- --ignored live_loot --nocapture`
    #[test]
    #[ignore]
    fn live_loot() {
        let w = WowUtils::new(core::Env::load());
        let group = std::env::var("WU_LH_GROUP").unwrap();
        w.inner.refresh_groups().unwrap();
        w.inner.cfg.lock().unwrap().loot_history_groups = vec![group.clone()];
        w.inner.sync_loot_history(true).unwrap();
        eprintln!("status: {:?}", w.inner.st.lock().unwrap().loot.get(&group).map(|s| s.status.clone()));
        for l in w.inner.common.log.lock().unwrap().iter().rev() {
            eprintln!("log {:?}: {}", l.level, l.text);
        }
    }

    /// Checks against a real WowUtils Bridge install (paths from the environment):
    /// WU_PAYLOAD = a Bridge cache/loot-<group>.json, WU_DATA = the data.lua it wrote,
    /// WU_SV = a wowutils.lua. `cargo test -- --ignored real_bridge_files`
    #[test]
    #[ignore]
    fn real_bridge_files() {
        let cache: Value = serde_json::from_slice(&std::fs::read(std::env::var("WU_PAYLOAD").unwrap()).unwrap()).unwrap();
        let payload = cache["payloadJson"].as_str().unwrap().to_string();
        let real = std::fs::read_to_string(std::env::var("WU_DATA").unwrap()).unwrap();
        let dir = std::env::temp_dir().join(format!("hearthlink-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let sv_path = PathBuf::from(std::env::var("WU_SV").unwrap());
        let db = read_db(&sv_path).unwrap().unwrap();
        let up = build_upload(&db, chrono::Utc::now(), false, &UploadFilter::Unfiltered, true).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("upload.json"), serde_json::to_vec_pretty(&up).unwrap()).unwrap();
        eprintln!("upload written to {}", dir.display());
        write_data_lua(&dir, &[payload]).unwrap();
        let ours = std::fs::read_to_string(dir.join("data.lua")).unwrap();
        let body = |s: &str| s.split_once("[\"groups\"]=").unwrap().1.to_string();
        let hash = |s: &str| s.split_whitespace().find_map(|w| w.strip_prefix("hash=")).unwrap().to_string();
        assert_eq!(hash(&ours), hash(&real), "hash differs");
        assert!(body(&ours) == body(&real), "data.lua body differs");
        eprintln!("upload: {} own, {} others, {} bytes", up["ownCharacters"].as_array().unwrap().len(), up["others"].as_array().unwrap().len(), serde_json::to_vec(&up).unwrap().len());
        std::fs::write(dir.join("upload.json"), serde_json::to_vec_pretty(&up).unwrap()).unwrap();
        eprintln!("written to {}", dir.display());
    }
}
