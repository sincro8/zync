//! Interface language (ADR 0007): pt-BR is the source language, plus English and Spanish.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    PtBr,
    En,
    Es,
}

/// `language` in `config.toml`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LanguagePref {
    #[default]
    #[serde(rename = "system")]
    System,
    #[serde(rename = "pt-BR")]
    PtBr,
    #[serde(rename = "en")]
    En,
    #[serde(rename = "es")]
    Es,
}

impl Lang {
    pub const ALL: [Lang; 3] = [Lang::PtBr, Lang::En, Lang::Es];
    /// Used when the system language is none of the three.
    pub const FALLBACK: Lang = Lang::En;

    pub fn code(self) -> &'static str {
        match self {
            Lang::PtBr => "pt-BR",
            Lang::En => "en",
            Lang::Es => "es",
        }
    }

    /// Maps a POSIX locale or BCP 47 tag (`pt_BR.UTF-8`, `es-MX`, `en`) to a language.
    pub fn from_tag(tag: &str) -> Option<Lang> {
        let primary = tag
            .split(['_', '-', '.', '@'])
            .next()
            .unwrap_or_default()
            .to_ascii_lowercase();
        match primary.as_str() {
            "pt" => Some(Lang::PtBr),
            "en" => Some(Lang::En),
            "es" => Some(Lang::Es),
            _ => None,
        }
    }

    /// Applies the user preference; `system` reads the environment.
    pub fn resolve(pref: LanguagePref) -> Lang {
        match pref {
            LanguagePref::System => Lang::from_env(),
            LanguagePref::PtBr => Lang::PtBr,
            LanguagePref::En => Lang::En,
            LanguagePref::Es => Lang::Es,
        }
    }

    pub fn from_env() -> Lang {
        Lang::from_env_with(|key| std::env::var(key).ok())
    }

    /// gettext order: the `LANGUAGE` list first, then the first non-empty of
    /// `LC_ALL`, `LC_MESSAGES` and `LANG`.
    pub fn from_env_with(get: impl Fn(&str) -> Option<String>) -> Lang {
        let non_empty = |key: &str| get(key).filter(|value| !value.trim().is_empty());
        if let Some(list) = non_empty("LANGUAGE")
            && let Some(lang) = list.split(':').find_map(Lang::from_tag)
        {
            return lang;
        }
        ["LC_ALL", "LC_MESSAGES", "LANG"]
            .into_iter()
            .find_map(non_empty)
            .and_then(|tag| Lang::from_tag(&tag))
            .unwrap_or(Lang::FALLBACK)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;

    fn env(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
        let map: HashMap<String, String> = pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        move |key| map.get(key).cloned()
    }

    #[test]
    fn tags() {
        assert_eq!(Lang::from_tag("pt_BR.UTF-8"), Some(Lang::PtBr));
        assert_eq!(Lang::from_tag("pt_PT"), Some(Lang::PtBr));
        assert_eq!(Lang::from_tag("es_MX.UTF-8"), Some(Lang::Es));
        assert_eq!(Lang::from_tag("en-US"), Some(Lang::En));
        assert_eq!(Lang::from_tag("EN"), Some(Lang::En));
        assert_eq!(Lang::from_tag("C"), None);
        assert_eq!(Lang::from_tag("fr_FR.UTF-8"), None);
    }

    #[test]
    fn env_precedence() {
        assert_eq!(Lang::from_env_with(env(&[])), Lang::En);
        assert_eq!(
            Lang::from_env_with(env(&[("LANG", "es_MX.UTF-8")])),
            Lang::Es
        );
        assert_eq!(
            Lang::from_env_with(env(&[("LANG", "es_MX.UTF-8"), ("LC_ALL", "pt_BR.UTF-8")])),
            Lang::PtBr
        );
        assert_eq!(
            Lang::from_env_with(env(&[("LANG", "pt_BR.UTF-8"), ("LC_MESSAGES", "en_US")])),
            Lang::En
        );
        assert_eq!(
            Lang::from_env_with(env(&[("LANGUAGE", "fr:es"), ("LANG", "pt_BR.UTF-8")])),
            Lang::Es
        );
        // An unsupported locale falls back to English instead of skipping to LANG.
        assert_eq!(
            Lang::from_env_with(env(&[("LC_ALL", "de_DE.UTF-8"), ("LANG", "pt_BR.UTF-8")])),
            Lang::En
        );
        assert_eq!(Lang::from_env_with(env(&[("LANG", "C.UTF-8")])), Lang::En);
        assert_eq!(
            Lang::from_env_with(env(&[("LANGUAGE", ""), ("LANG", "es")])),
            Lang::Es
        );
    }

    #[test]
    fn explicit_preference_wins() {
        assert_eq!(Lang::resolve(LanguagePref::Es), Lang::Es);
        assert_eq!(Lang::resolve(LanguagePref::PtBr), Lang::PtBr);
        assert_eq!(Lang::resolve(LanguagePref::En), Lang::En);
    }
}
