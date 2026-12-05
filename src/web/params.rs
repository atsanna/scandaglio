//! Parametri della pagina dei risultati e opzioni di ricerca che ne derivano.

use super::prefs::Prefs;
use super::util::enc;
use crate::search::{SearchOptions, Vertical};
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
        s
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

pub(crate) fn options(p: &Params, prefs: &Prefs) -> SearchOptions {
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
    }
}
