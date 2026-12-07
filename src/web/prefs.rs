// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Preferenze di chi cerca, salvate solo in un cookie del browser.

use axum::http::{header, HeaderMap};

// ---------------------------------------------------------------- preferenze

pub(crate) const COOKIE: &str = "scandaglio";

#[derive(Clone)]
pub(crate) struct Prefs {
    pub(crate) per_page: usize,
    pub(crate) new_tab: bool,
    pub(crate) lang: Option<String>,
    pub(crate) autocomplete: bool,
    /// SafeSearch: nasconde i siti per adulti.
    pub(crate) safe: bool,
    /// Lingua dell'interfaccia scelta nelle impostazioni (None = automatica).
    pub(crate) ui: Option<String>,
    /// Profilo di ordinamento scelto nelle impostazioni (None = quello del sito, "-" = nessuno).
    pub(crate) profile: Option<String>,
    /// Effetto della home scelto nelle impostazioni (None = quello del sito, ui.home_effect).
    pub(crate) fx: Option<String>,
    /// Tema: "light" o "dark"; None = quello del sistema.
    pub(crate) theme: Option<String>,
    /// Lingua dell'interfaccia in uso: la scelta, o quella del browser, o la predefinita.
    pub(crate) l: crate::i18n::L,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { per_page: crate::config::current().search.results_per_page, new_tab: false, lang: None, autocomplete: true, safe: true, ui: None, profile: None, fx: None, theme: None, l: crate::i18n::L::default_lang() }
    }
}

impl Prefs {
    pub(crate) fn from_headers(h: &HeaderMap) -> Self {
        let mut p = Self::from_cookie(h);
        let accept = h.get(header::ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok());
        p.l = crate::i18n::L::choose(p.ui.as_deref(), accept);
        p
    }

    fn from_cookie(h: &HeaderMap) -> Self {
        let mut p = Prefs::default();
        let Some(raw) = h.get(header::COOKIE).and_then(|v| v.to_str().ok()) else { return p };
        let Some(val) = raw.split(';').find_map(|c| c.trim().strip_prefix(&format!("{COOKIE}="))) else {
            return p;
        };
        for (k, v) in url::form_urlencoded::parse(val.as_bytes()) {
            match k.as_ref() {
                "n" => p.per_page = v.parse().unwrap_or(10),
                "tab" => p.new_tab = v == "1",
                "lang" if !v.is_empty() && v.len() <= 8 => p.lang = Some(v.to_lowercase()),
                "ac" => p.autocomplete = v != "0",
                "safe" => p.safe = v != "0",
                "ui" if !v.is_empty() && v.len() <= 8 => p.ui = Some(v.to_lowercase()),
                "pr" => p.profile = profile_pref(&v),
                "fx" => p.fx = fx_pref(&v),
                "th" => p.theme = theme_pref(&v),
                _ => {}
            }
        }
        p.per_page = match p.per_page {
            10 | 20 | 30 | 50 => p.per_page,
            _ => 10,
        };
        p
    }

    pub(crate) fn to_cookie(&self) -> String {
        let mut s = url::form_urlencoded::Serializer::new(String::new());
        s.append_pair("n", &self.per_page.to_string());
        s.append_pair("tab", if self.new_tab { "1" } else { "0" });
        s.append_pair("lang", self.lang.as_deref().unwrap_or(""));
        s.append_pair("ac", if self.autocomplete { "1" } else { "0" });
        s.append_pair("safe", if self.safe { "1" } else { "0" });
        s.append_pair("ui", self.ui.as_deref().unwrap_or(""));
        s.append_pair("pr", self.profile.as_deref().unwrap_or(""));
        s.append_pair("fx", self.fx.as_deref().unwrap_or(""));
        s.append_pair("th", self.theme.as_deref().unwrap_or(""));
        format!("{COOKIE}={}; Path=/; Max-Age=31536000; SameSite=Lax", s.finish())
    }
}

/// Effetti della home: carta nautica, onda, particelle, ricerche, nessuno.
pub(crate) const EFFECTS: [&str; 5] = ["chart", "wave", "particles", "queries", "none"];

/// Il tema delle impostazioni: chiaro o scuro; altro = quello del sistema.
pub(crate) fn theme_pref(v: &str) -> Option<String> {
    matches!(v.trim(), "light" | "dark").then(|| v.trim().to_string())
}

/// L'effetto delle impostazioni, se è uno di quelli conosciuti; vuoto = quello del sito.
pub(crate) fn fx_pref(v: &str) -> Option<String> {
    EFFECTS.contains(&v.trim()).then(|| v.trim().to_string())
}

impl Prefs {
    /// L'effetto della home da usare: quello scelto, altrimenti quello del sito.
    pub(crate) fn effect(&self) -> String {
        self.fx.clone().or_else(|| fx_pref(&crate::config::current().ui.home_effect)).unwrap_or_else(|| "chart".into())
    }
}

/// Il profilo delle impostazioni, se è una chiave valida o "-" (nessuno); vuoto = quello del sito.
pub(crate) fn profile_pref(v: &str) -> Option<String> {
    let v = v.trim();
    (v == crate::profiles::NONE || crate::profiles::rules::valid_key(v)).then(|| v.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preferenze() {
        let p = Prefs { per_page: 30, new_tab: true, lang: Some("it".into()), autocomplete: false, safe: false, ui: Some("fr".into()), profile: Some("notizie".into()), ..Default::default() };
        let cookie = p.to_cookie();
        let value = cookie.split(';').next().unwrap();
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, format!("altro=1; {value}").parse().unwrap());
        let back = Prefs::from_headers(&h);
        assert_eq!((back.per_page, back.new_tab, back.lang.as_deref(), back.autocomplete, back.safe), (30, true, Some("it"), false, false));
        assert_eq!((back.ui.as_deref(), back.l.code()), (Some("fr"), "fr"));
        assert_eq!(back.profile.as_deref(), Some("notizie"));
        let p = Prefs { fx: Some("wave".into()), ..Default::default() };
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, p.to_cookie().split(';').next().unwrap().parse().unwrap());
        assert_eq!(Prefs::from_headers(&h).effect(), "wave");
        assert_eq!(fx_pref("<b>"), None);
    }

    #[test]
    fn profilo_nel_cookie() {
        let read = |v: &str| {
            let mut h = HeaderMap::new();
            h.insert(header::COOKIE, format!("{COOKIE}=n=10&pr={v}").parse().unwrap());
            Prefs::from_headers(&h).profile
        };
        assert_eq!(read("blog"), Some("blog".into()));
        assert_eq!(read("-"), Some("-".into()));
        assert_eq!(read(""), None);
        assert_eq!(read("%3Cb%3E"), None);
        // Cookie vecchi, senza profilo: quello del sito.
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, format!("{COOKIE}=n=20").parse().unwrap());
        assert_eq!(Prefs::from_headers(&h).profile, None);
    }
}
