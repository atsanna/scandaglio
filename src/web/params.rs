// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Parametri della pagina dei risultati e opzioni di ricerca che ne derivano.

use super::prefs::Prefs;
use super::util::enc;
use crate::profiles::Active;
use crate::search::{SearchOptions, Vertical};
use std::sync::Arc;
use serde::Deserialize;

/// Parametri della pagina dei risultati.
#[derive(Deserialize, Default, Clone)]
pub(crate) struct Params {
    pub(crate) q: Option<String>,
    pub(crate) p: Option<usize>,
    /// Periodo: h, d, w, m, y.
    pub(crate) t: Option<String>,
    /// Lingua dei risultati.
    pub(crate) lr: Option<String>,
    /// Alla lettera.
    pub(crate) v: Option<String>,
    /// Pagine simili a questo id.
    pub(crate) simili: Option<u64>,
    /// Scheda: img, news, video (vuoto = tutti).
    pub(crate) tab: Option<String>,
    /// Profilo di ordinamento (chiave; "-" = nessuno; assente = quello predefinito).
    pub(crate) pr: Option<String>,
}

impl Params {
    pub(crate) fn q(&self) -> String {
        self.q.clone().unwrap_or_default()
    }
    pub(crate) fn t(&self) -> Option<&str> {
        self.t.as_deref().filter(|t| PERIODS.iter().any(|(k, _, _)| k == t))
    }
    pub(crate) fn lr(&self) -> Option<&str> {
        self.lr.as_deref().filter(|l| !l.is_empty() && l.len() <= 8 && l.chars().all(|c| c.is_ascii_alphabetic()))
    }
    pub(crate) fn verbatim(&self) -> bool {
        self.v.as_deref() == Some("1")
    }
    /// Il profilo chiesto nell'indirizzo, se ha la forma di una chiave (o "-" = nessuno).
    pub(crate) fn pr(&self) -> Option<&str> {
        self.pr.as_deref().map(str::trim).filter(|k| k.is_empty() || *k == crate::profiles::NONE || crate::profiles::rules::valid_key(k))
    }
    /// URL della ricerca con uno o più parametri cambiati.
    pub(crate) fn url(&self, q: &str, t: Option<&str>, lr: Option<&str>, v: bool) -> String {
        let mut s = format!("/search?q={}", enc(q));
        if let Some(t) = t {
            s.push_str(&format!("&t={t}"));
        }
        if let Some(l) = lr {
            s.push_str(&format!("&lr={}", enc(l)));
        }
        if v {
            s.push_str("&v=1");
        }
        if let Some(tab) = self.tab() {
            s.push_str(&format!("&tab={tab}"));
        }
        if let Some(pr) = self.pr() {
            s.push_str(&format!("&pr={}", enc(if pr.is_empty() { crate::profiles::NONE } else { pr })));
        }
        s
    }

    /// Stessa ricerca e stessi filtri con un altro profilo.
    pub(crate) fn profile_url(&self, key: &str) -> String {
        let base = Params { pr: Some(key.to_string()), ..self.clone() };
        base.url(&self.q(), self.t(), self.lr(), self.verbatim())
    }

    /// La scheda attiva, solo se è una di quelle conosciute.
    pub(crate) fn tab(&self) -> Option<&str> {
        self.tab.as_deref().filter(|t| matches!(*t, "img" | "news" | "video"))
    }

    pub(crate) fn vertical(&self) -> Vertical {
        match self.tab() {
            Some("img") => Vertical::Images,
            Some("news") => Vertical::News,
            Some("video") => Vertical::Video,
            _ => Vertical::All,
        }
    }

    /// Stessa ricerca e stessi filtri, in un'altra scheda.
    pub(crate) fn tab_url(&self, tab: Option<&str>) -> String {
        let base = Params { tab: tab.map(String::from), ..self.clone() };
        base.url(&self.q(), self.t(), self.lr(), self.verbatim())
    }
    pub(crate) fn same(&self, q: &str) -> String {
        self.url(q, self.t(), self.lr(), self.verbatim())
    }
}

/// (codice, chiave del catalogo con il nome, durata in secondi).
pub(crate) const PERIODS: [(&str, &str, i64); 5] = [
    ("h", "periods.h", 3600),
    ("d", "periods.d", 86_400),
    ("w", "periods.w", 7 * 86_400),
    ("m", "periods.m", 31 * 86_400),
    ("y", "periods.y", 366 * 86_400),
];

/// Le opzioni della ricerca; `profile` è il profilo già scelto (AppState::profile_for).
pub(crate) fn options(p: &Params, prefs: &Prefs, profile: Option<Arc<Active>>) -> SearchOptions {
    let now = chrono::Utc::now().timestamp();
    SearchOptions {
        page: p.p.unwrap_or(1).clamp(1, 60),
        per_page: prefs.per_page,
        since: p.t().and_then(|t| PERIODS.iter().find(|(k, _, _)| *k == t)).map(|(_, _, s)| now - s),
        lang: p.lr().map(String::from),
        verbatim: p.verbatim(),
        pref_lang: prefs.lang.clone(),
        use_boosts: true,
        safe: prefs.safe,
        vertical: p.vertical(),
        semantic: true,
        ui_lang: Some(prefs.l.code().to_string()),
        profile,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profilo_nell_indirizzo() {
        let p = Params { q: Some("gatti neri".into()), pr: Some("notizie".into()), ..Default::default() };
        assert_eq!(p.same("gatti"), "/search?q=gatti&pr=notizie");
        assert_eq!(p.profile_url("-"), "/search?q=gatti+neri&pr=-");
        assert_eq!(p.tab_url(Some("news")), "/search?q=gatti+neri&tab=news&pr=notizie");
        // pr= vuoto vuol dire nessun profilo, e resta tale nei link.
        let none = Params { pr: Some(String::new()), ..p.clone() };
        assert_eq!(none.same("x"), "/search?q=x&pr=-");
        // Una chiave non valida si ignora.
        let bad = Params { pr: Some("<script>".into()), ..p.clone() };
        assert_eq!(bad.pr(), None);
        assert_eq!(bad.same("x"), "/search?q=x");
        let plain = Params { q: Some("x".into()), ..Default::default() };
        assert_eq!(plain.same("x"), "/search?q=x");
        let o = options(&p, &Prefs::default(), None);
        assert!(o.profile.is_none());
    }
}
