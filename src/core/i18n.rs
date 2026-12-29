//! Lightweight English / German localization with no extra dependencies.
//!
//! Unit tests that don't call [`Env::load`] stay deterministically in English because
//! `ACTIVE` defaults to `0` (`Lang::En`).

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU8, Ordering};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LangPref {
    #[default]
    Auto,
    En,
    De,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    En,
    De,
}

impl LangPref {
    pub const ALL: [LangPref; 3] = [LangPref::Auto, LangPref::En, LangPref::De];

    pub fn label(self) -> &'static str {
        match self {
            LangPref::Auto => tr("System", "System"),
            LangPref::En => "English",
            LangPref::De => "Deutsch",
        }
    }

    pub fn hint(self) -> &'static str {
        match self {
            LangPref::Auto => match detect_system_lang() {
                Lang::De => tr("Follows your desktop language (Deutsch).", "Folgt deiner Systemsprache (Deutsch)."),
                Lang::En => tr("Follows your desktop language (English).", "Folgt deiner Systemsprache (English)."),
            },
            LangPref::En => tr("Always use English.", "Immer Englisch verwenden."),
            LangPref::De => tr("Always use German.", "Immer Deutsch verwenden."),
        }
    }
}

static ACTIVE: AtomicU8 = AtomicU8::new(0);

pub fn parse_locale(value: &str) -> Lang {
    let v = value.trim().to_ascii_lowercase();
    if v.starts_with("de") {
        Lang::De
    } else {
        Lang::En
    }
}

pub fn detect_system_lang() -> Lang {
    for var in ["LC_ALL", "LC_MESSAGES", "LANG"] {
        if let Ok(v) = std::env::var(var) {
            if !v.trim().is_empty() {
                return parse_locale(&v);
            }
        }
    }
    Lang::En
}

pub fn set_pref(pref: LangPref) {
    let resolved = match pref {
        LangPref::Auto => detect_system_lang(),
        LangPref::En => Lang::En,
        LangPref::De => Lang::De,
    };
    ACTIVE.store(if resolved == Lang::De { 1 } else { 0 }, Ordering::Relaxed);
}

#[cfg(test)]
#[inline]
pub fn lang() -> Lang {
    if ACTIVE.load(Ordering::Relaxed) == 1 {
        Lang::De
    } else {
        Lang::En
    }
}

#[inline]
pub fn is_de() -> bool {
    ACTIVE.load(Ordering::Relaxed) == 1
}

#[inline]
pub fn tr<'a>(en: &'a str, de: &'a str) -> &'a str {
    if is_de() {
        de
    } else {
        en
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_locales() {
        assert_eq!(parse_locale("de_DE.UTF-8"), Lang::De);
        assert_eq!(parse_locale("de"), Lang::De);
        assert_eq!(parse_locale("DE_AT"), Lang::De);
        assert_eq!(parse_locale("en_US.UTF-8"), Lang::En);
        assert_eq!(parse_locale("C"), Lang::En);
        assert_eq!(parse_locale(""), Lang::En);
    }

    #[test]
    fn tr_defaults_to_english_and_switches() {
        set_pref(LangPref::En);
        assert_eq!(lang(), Lang::En);
        assert!(!is_de());
        assert_eq!(tr("Hello", "Hallo"), "Hello");

        set_pref(LangPref::De);
        assert_eq!(lang(), Lang::De);
        assert!(is_de());
        assert_eq!(tr("Hello", "Hallo"), "Hallo");

        // Restore default so other tests aren't affected.
        set_pref(LangPref::En);
    }
}
