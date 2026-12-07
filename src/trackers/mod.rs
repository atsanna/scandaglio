// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Tracker di terze parti: script, pixel, iframe e fogli di un altro sito
//! che compaiono nella lista EasyPrivacy (data/liste/tracker.txt, scaricata e
//! ridotta da `scandaglio liste`). Il crawler conta per ogni pagina i siti
//! traccianti distinti da cui la pagina carica qualcosa; la ricerca abbassa
//! un poco le pagine che ne hanno (search.tracker_weight).

pub(crate) mod easylist;

use crate::urlnorm;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use url::Url;

/// La lista ridotta, nella cartella dei dati.
pub const LIST: &str = "liste/tracker.txt";

/// Conteggio sconosciuto: pagina importata da Common Crawl (solo testo),
/// archiviata prima di questa funzione o senza lista dei tracker.
pub const UNKNOWN: i64 = -1;

/// Domini traccianti e regole sui percorsi, pronti per il confronto.
#[derive(Default)]
pub struct List {
    domains: HashSet<String>,
    paths: HashMap<String, Vec<String>>,
    allowed: HashSet<String>,
}

impl List {
    /// Dalle righe della lista ridotta (vedi easylist::reduce).
    pub fn from_lines<'a>(lines: impl IntoIterator<Item = &'a str>) -> Self {
        let mut l = List::default();
        for line in lines.into_iter().map(str::trim).filter(|x| !x.is_empty() && !x.starts_with('#')) {
            if let Some(d) = line.strip_prefix("@@") {
                l.allowed.insert(d.to_string());
                continue;
            }
            let end = line.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))).unwrap_or(line.len());
            let (d, p) = line.split_at(end);
            if p.is_empty() {
                l.domains.insert(d.to_string());
            } else {
                l.paths.entry(d.to_string()).or_default().push(p.to_string());
            }
        }
        l
    }

    /// La lista salvata nella cartella dei dati, se c'è.
    pub fn load(data: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(data.join(LIST)).ok()?;
        let l = List::from_lines(text.lines());
        (!l.is_empty()).then_some(l)
    }

    pub fn is_empty(&self) -> bool {
        self.domains.is_empty() && self.paths.is_empty()
    }

    pub fn len(&self) -> usize {
        self.domains.len() + self.paths.values().map(Vec::len).sum::<usize>()
    }

    /// Vero se l'indirizzo è di un tracker secondo la lista.
    pub fn matches(&self, u: &Url) -> bool {
        let Some(host) = u.host_str() else { return false };
        let host = host.to_ascii_lowercase();
        let suffixes = urlnorm::host_suffixes(&host);
        if suffixes.iter().any(|s| self.allowed.contains(s)) {
            return false;
        }
        if suffixes.iter().any(|s| self.domains.contains(s)) {
            return true;
        }
        // Il resto dell'indirizzo dopo il nome del sito: porta, percorso, domanda.
        let s = u.as_str();
        let rest = s.find(host.as_str()).map(|i| &s[i + host.len()..]).unwrap_or("");
        suffixes
            .iter()
            .filter_map(|d| self.paths.get(d))
            .flatten()
            .any(|p| easylist::pattern_matches(p, rest))
    }
}

/// Secondi livelli usati come suffissi pubblici sotto i domini nazionali
/// (co.uk, com.br, gov.it…): bastano per distinguere i siti fra loro.
const SECOND_LEVEL: &[&str] = &[
    "ac", "co", "com", "edu", "gob", "go", "gov", "gouv", "ltd", "me", "mil", "ne", "net", "nhs", "nic", "nom",
    "or", "org", "plc", "sch", "asso", "info", "biz",
];

/// Il sito di un nome (dominio registrabile, in modo approssimato):
/// "www.repubblica.it" → "repubblica.it", "news.bbc.co.uk" → "bbc.co.uk".
pub fn site(host: &str) -> String {
    let host = host.split(':').next().unwrap_or(host).trim_end_matches('.').to_ascii_lowercase();
    if host.parse::<std::net::Ipv4Addr>().is_ok() || host.starts_with('[') {
        return host;
    }
    let labels: Vec<&str> = host.split('.').collect();
    let n = labels.len();
    if n <= 2 {
        return host;
    }
    let keep = if labels[n - 1].len() == 2 && SECOND_LEVEL.contains(&labels[n - 2]) { 3 } else { 2 };
    labels[n.saturating_sub(keep)..].join(".")
}

/// Siti traccianti distinti fra le risorse di una pagina che stanno su un altro
/// sito, in ordine alfabetico.
pub fn found(page: &Url, resources: &[Url], list: &List) -> Vec<String> {
    let own = site(page.host_str().unwrap_or(""));
    let mut out: BTreeSet<String> = BTreeSet::new();
    for r in resources {
        let Some(h) = r.host_str() else { continue };
        let s = site(h);
        if s != own && !out.contains(&s) && list.matches(r) {
            out.insert(s);
        }
    }
    out.into_iter().collect()
}

/// Fattore di ordinamento per una pagina con `n` tracker: 1 se non ne ha o se
/// non si sa (n < 0), poi scende piano col logaritmo: con peso 0,15 vale circa
/// 0,91 con un tracker, 0,83 con tre, 0,74 con dieci.
pub fn factor(weight: f32, n: i64) -> f32 {
    if weight <= 0.0 || n <= 0 {
        return 1.0;
    }
    1.0 / (1.0 + weight * (1.0 + n as f32).ln())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list() -> List {
        List::from_lines(["google-analytics.com", "googletagmanager.com", "doubleclick.net", "facebook.com/tr?", "connect.facebook.net^*/fbds.js", "@@ok.doubleclick.net"])
    }

    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn siti() {
        assert_eq!(site("www.repubblica.it"), "repubblica.it");
        assert_eq!(site("news.bbc.co.uk"), "bbc.co.uk");
        assert_eq!(site("esempio.com.br:8080"), "esempio.com.br");
        assert_eq!(site("stats.g.doubleclick.net"), "doubleclick.net");
        assert_eq!(site("localhost"), "localhost");
        assert_eq!(site("10.0.0.1"), "10.0.0.1");
    }

    #[test]
    fn confronto_con_la_lista() {
        let l = list();
        assert!(l.matches(&u("https://www.google-analytics.com/analytics.js")));
        assert!(l.matches(&u("https://stats.g.doubleclick.net/x")));
        assert!(!l.matches(&u("https://ok.doubleclick.net/x")), "eccezione");
        assert!(l.matches(&u("https://www.facebook.com/tr?id=1&ev=PageView")));
        assert!(!l.matches(&u("https://www.facebook.com/esempio")));
        assert!(l.matches(&u("https://connect.facebook.net/it_IT/fbds.js")));
        assert!(!l.matches(&u("https://connect.facebook.net/it_IT/sdk.js")));
        assert!(!l.matches(&u("https://notgoogle-analytics.com/x")));
        assert_eq!(l.len(), 5);
    }

    #[test]
    fn solo_terze_parti_e_distinti() {
        let l = list();
        let page = u("https://www.google-analytics.com/blog/");
        let res = vec![
            u("https://www.google-analytics.com/analytics.js"),
            u("https://www.googletagmanager.com/gtag/js?id=G-1"),
            u("https://stats.g.doubleclick.net/a"),
            u("https://td.doubleclick.net/b"),
            u("https://cdn.esempio.it/app.js"),
        ];
        // Lo script del sito stesso non conta; i due di doubleclick.net contano una volta.
        assert_eq!(found(&page, &res, &l), vec!["doubleclick.net", "googletagmanager.com"]);
    }

    #[test]
    fn fattore_dolce() {
        assert_eq!(factor(0.15, -1), 1.0);
        assert_eq!(factor(0.15, 0), 1.0);
        assert_eq!(factor(0.0, 9), 1.0);
        let (a, b, c) = (factor(0.15, 1), factor(0.15, 3), factor(0.15, 10));
        assert!(1.0 > a && a > b && b > c && c > 0.7, "{a} {b} {c}");
        assert!((a - 0.906).abs() < 0.01);
    }

    /// Dalla pagina HTML al conteggio, come nel crawler.
    #[test]
    fn conteggio_su_una_pagina() {
        let l = List::from_lines(["google-analytics.com", "googletagmanager.com", "hotjar.com", "facebook.com/tr?", "doubleclick.net"]);
        let html = r#"<html><head><title>Notizia</title>
            <script async src="https://www.googletagmanager.com/gtag/js?id=G-1"></script>
            <script>window.dataLayer=[];(function(h){h.src='https://static.hotjar.com/c/hotjar-9.js'})(document)</script>
            <link rel="stylesheet" href="https://cdn.esempio.it/stile.css">
            <link rel="preconnect" href="https://www.google-analytics.com"></head>
            <body><p>Testo della notizia abbastanza lungo da essere una pagina vera.</p>
            <img src="https://www.facebook.com/tr?id=1&ev=PageView" width="1" height="1">
            <img src="https://www.facebook.com/images/logo.png">
            <iframe src="https://www.youtube.com/embed/abc"></iframe>
            <a href="https://doubleclick.net/link">un link non è una risorsa</a></body></html>"#;
        let page = u("https://www.esempio.it/notizia");
        let p = crate::parse::parse(html, &page);
        assert_eq!(found(&page, &p.resources, &l), vec!["facebook.com", "google-analytics.com", "googletagmanager.com", "hotjar.com"]);
        // Una pagina pulita: zero tracker, non «non si sa».
        let clean = crate::parse::parse(r#"<html><body><p>Solo testo.</p><img src="/logo.png"></body></html>"#, &page);
        assert!(found(&page, &clean.resources, &l).is_empty());
    }
}
