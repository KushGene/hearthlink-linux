//! Curated, player-friendly release highlights shown inside Hearthlink.
//! Internal/technical changes stay on GitHub (CHANGELOG.md).

use crate::core;

pub struct Entry {
    pub version: &'static str,
    pub date: &'static str,
    pub summary_en: &'static str,
    pub summary_de: &'static str,
    pub items_en: &'static [&'static str],
    pub items_de: &'static [&'static str],
}

impl Entry {
    pub fn summary(&self) -> &'static str {
        core::i18n::tr(self.summary_en, self.summary_de)
    }

    pub fn items(&self) -> &'static [&'static str] {
        if core::i18n::is_de() {
            self.items_de
        } else {
            self.items_en
        }
    }
}

pub const RELEASES: &[Entry] = &[
    Entry {
        version: "1.6.2",
        date: "2027-01-02",
        summary_en: "WowUtils Bridge 1.3.0, direct CurseForge app links, and quieter multi-version addon notices.",
        summary_de: "WowUtils Bridge 1.3.0, direkte CurseForge-App-Links und schließbare Addon-Hinweise.",
        items_en: &[
            "Updated WowUtils to follow Bridge 1.3.0: sends equipped, bag, and bank items (`itemCache2`), supports the v2 character upload format with roster filtering, and keeps `wowutils_data.toc` in sync with your WoW version.",
            "CurseForge addon links now detect an installed CurseForge desktop app and open the addon directly there instead of in the browser (with automatic browser fallback).",
            "You can now dismiss \"missing in some WoW versions\" addon notices in WowUtils and Wowhead if you only use an addon in e.g. Retail.",
            "TradeSkillMaster no longer asks for the obsolete `TradeSkillMaster_AppHelper` addon.",
        ],
        items_de: &[
            "WowUtils auf Bridge 1.3.0 aktualisiert: sendet jetzt angelegte, Taschen- und Bank-Items, nutzt das neue v2-Upload-Format mit Roster-Filterung und übernimmt die WoW-Interface-Version automatisch für `wowutils_data.toc`.",
            "CurseForge-Addon-Links erkennen jetzt eine installierte CurseForge-App und öffnen Addons direkt dort statt im Browser (mit automatischem Browser-Fallback).",
            "Hinweise wie „Addon fehlt in einigen WoW-Versionen“ lassen sich bei WowUtils und Wowhead jetzt ausblenden, falls du ein Addon z. B. nur in Retail nutzt.",
            "TradeSkillMaster verlangt nicht mehr nach dem veralteten Addon `TradeSkillMaster_AppHelper`.",
        ],
    },
    Entry {
        version: "1.6.1",
        date: "2026-12-29",
        summary_en: "Clearer addon notices, German & English support, and smoother everyday use.",
        summary_de: "Klarere Addon-Hinweise, Deutsch & Englisch sowie eine angenehmere Bedienung.",
        items_en: &[
            "Missing addons and WoW folders are now clearly flagged on the Overview, sidebar, and tray icon, with direct buttons to install addons, open Settings, or visit CurseForge/Wago.",
            "Added English and German language support. Hearthlink follows your system language automatically, and you can switch it anytime in Settings.",
            "Added this \"What's new\" page with a small badge after updates so you can quickly see what changed.",
            "Settings now has a native \"Browse…\" folder picker, Enter-key support, clearer folder error messages, and easier-to-read service rows.",
            "Overview now includes a \"Sync all\" button, separates turned-off services, lets you click anywhere on a card, and asks before logging out or removing a team or TradeSkillMaster.",
            "Fixed a bug where Retail hotfixes in Wowhead stayed marked as new and re-uploaded every time you clicked \"Upload now\".",
            "The Activity log now has an \"Issues\" filter to show only warnings and errors.",
            "Significantly lower CPU usage at startup and while idling in the tray.",
        ],
        items_de: &[
            "Fehlende Addons und WoW-Ordner werden jetzt in der Übersicht, Seitenleiste und im Tray-Icon klar markiert – mit direkten Buttons zum Installieren, für die Einstellungen oder CurseForge/Wago.",
            "Hearthlink ist jetzt auf Deutsch und Englisch verfügbar. Es erkennt deine Systemsprache automatisch; du kannst sie jederzeit in den Einstellungen ändern.",
            "Neue Seite „Was ist neu“ mit einem kleinen Hinweis-Badge nach Updates, damit du sofort siehst, was sich für dich geändert hat.",
            "In den Einstellungen gibt es jetzt einen „Durchsuchen…“-Ordnerdialog, Enter-Unterstützung, verständlichere Fehlermeldungen und übersichtlichere Dienst-Zeilen.",
            "Die Übersicht bietet jetzt „Alle synchronisieren“, trennt ausgeschaltete Dienste, macht ganze Karten klickbar und fragt vor dem Abmelden oder Entfernen von Teams bzw. TradeSkillMaster noch einmal nach.",
            "Fehler behoben, durch den Retail-Hotfixes bei Wowhead als „neu“ hängen blieben und bei jedem Klick auf „Jetzt hochladen“ erneut gesendet wurden.",
            "Im Aktivitätsverlauf gibt es jetzt einen Filter „Probleme“, der nur Warnungen und Fehler anzeigt.",
            "Deutlich geringere CPU-Auslastung beim Start und im Hintergrund (Tray).",
        ],
    },
    Entry {
        version: "1.6.0",
        date: "2026-12-28",
        summary_en: "Removed Goblinwise and updated Wowhead, wowaudit, and WowUtils.",
        summary_de: "Goblinwise entfernt sowie Wowhead, wowaudit und WowUtils aktualisiert.",
        items_en: &[
            "Removed Goblinwise because the Goblinwise server is no longer running.",
            "Updated Wowhead for WoW Forever PTR/Beta compatibility.",
            "Updated wowaudit with Gargul wishlist/loot history and soft-reserve support.",
            "Updated WowUtils with WoW Forever loot sync and better multi-game wishlist handling.",
        ],
        items_de: &[
            "Goblinwise wurde entfernt, da der Dienst nicht mehr betrieben wird.",
            "Wowhead für WoW Forever PTR/Beta aktualisiert.",
            "wowaudit unterstützt jetzt Gargul-Wunschlisten/Loot-Historie und Soft-Reserves.",
            "WowUtils unterstützt jetzt WoW-Forever-Loot-Sync und trennt Wunschlisten sauberer nach Spielversion.",
        ],
    },
    Entry {
        version: "1.4.0",
        date: "2026-11-09",
        summary_en: "A cleaner tray menu, notification levels, and calmer pages.",
        summary_de: "Aufgeräumteres Tray-Menü, Benachrichtigungsstufen und ruhigere Seiten.",
        items_en: &[
            "Each service now has its own tray submenu with a status dot, quick action, and shortcut.",
            "Added \"Upload everything now\", notification levels (Off / Important only / All), and desktop startup right in the tray menu.",
            "Moved versions, paths, logs, and extra links into collapsible Details sections.",
        ],
        items_de: &[
            "Jeder Dienst hat jetzt ein eigenes Untermenü im Tray mit Statuspunkt, Schnellaktion und Direktlink.",
            "„Alles jetzt hochladen“, Benachrichtigungsstufen (Aus / Nur Wichtiges / Alle) und Autostart direkt im Tray-Menü.",
            "Versionen, Pfade, Logs und zusätzliche Links liegen jetzt übersichtlich in einklappbaren Details-Bereichen.",
        ],
    },
    Entry {
        version: "1.3.1",
        date: "2026-11-08",
        summary_en: "Built-in Hearthlink updates with one-click install.",
        summary_de: "Integrierte Hearthlink-Updates mit Installation per Klick.",
        items_en: &[
            "Check for updates, install them from inside Hearthlink, and restart when you are ready. Settings and logins are kept.",
        ],
        items_de: &[
            "Updates können direkt in Hearthlink geprüft, installiert und per Neustart übernommen werden. Einstellungen und Anmeldungen bleiben erhalten.",
        ],
    },
    Entry {
        version: "1.3.0",
        date: "2026-11-07",
        summary_en: "Added TradeSkillMaster support.",
        summary_de: "TradeSkillMaster-Unterstützung hinzugefügt.",
        items_en: &[
            "Hearthlink installs, updates, and starts the official TradeSkillMaster Linux app automatically, including an app menu entry.",
        ],
        items_de: &[
            "Hearthlink installiert, aktualisiert und startet die offizielle TradeSkillMaster-App für Linux automatisch, inkl. Eintrag im Anwendungsmenü.",
        ],
    },
];

/// True when the user has already finished first-run setup and hasn't opened
/// "What's new" for the current version yet.
pub fn has_unread(first_run_done: bool, last_seen: Option<&str>) -> bool {
    if !first_run_done {
        return false;
    }
    match last_seen {
        None => true,
        Some(seen) => core::version_cmp(env!("CARGO_PKG_VERSION"), seen).is_gt(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn current_version_has_highlights() {
        assert_eq!(RELEASES[0].version, env!("CARGO_PKG_VERSION"));
        assert!(!RELEASES[0].items_en.is_empty());
        assert_eq!(RELEASES[0].items_en.len(), RELEASES[0].items_de.len());
    }

    #[test]
    fn unread_badge_logic() {
        assert!(!has_unread(false, None));
        assert!(!has_unread(false, Some("1.0.0")));
        assert!(has_unread(true, None));
        assert!(has_unread(true, Some("1.6.0")));
        assert!(!has_unread(true, Some(env!("CARGO_PKG_VERSION"))));
        assert!(!has_unread(true, Some("9.9.9")));
    }
}
