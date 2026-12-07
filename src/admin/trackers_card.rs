// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Scheda «Tracker di terze parti» della Panoramica: pagine contate, con e
//! senza tracker, tracker più diffusi. I conteggi vengono dalla fotografia
//! dell'archivio (stats_cache), rifatta ogni 2 minuti.

use super::format::{dec, int};
use super::layout::bar_row;
use crate::i18n::L;
use crate::web::esc;
use rusqlite::Connection;
use std::collections::HashMap;

/// Tracker più diffusi mostrati nella scheda.
const TOP: usize = 10;

#[derive(Default, Clone)]
pub struct Stats {
    /// Pagine col conteggio noto, e fra queste quelle con almeno un tracker.
    pub known: i64,
    pub with: i64,
    /// Tracker contati in tutto (per la media).
    pub total: i64,
    /// Siti traccianti più diffusi: (sito, pagine).
    pub top: Vec<(String, i64)>,
}

/// Conteggi dall'archivio. Legge solo l'indice parziale pages_trackers (le
/// pagine col conteggio noto), non la tabella intera; un archivio non ancora
/// aggiornato (senza le colonne) dà zero.
pub fn compute(c: &Connection) -> Stats {
    let mut s = Stats::default();
    let Ok(mut st) = c.prepare(
        "SELECT p.trackers, p.tracker_hosts FROM pages p JOIN urls u ON u.id = p.url_id WHERE p.trackers >= 0 AND u.origin IS NULL",
    ) else { return s };
    let Ok(mut rows) = st.query([]) else { return s };
    let mut by_site: HashMap<String, i64> = HashMap::new();
    while let Ok(Some(r)) = rows.next() {
        let (n, hosts): (i64, String) = match (r.get(0), r.get(1)) {
            (Ok(n), Ok(h)) => (n, h),
            _ => continue,
        };
        s.known += 1;
        if n > 0 {
            s.with += 1;
            s.total += n;
            for h in hosts.split_whitespace() {
                *by_site.entry(h.to_string()).or_default() += 1;
            }
        }
    }
    let mut top: Vec<(String, i64)> = by_site.into_iter().collect();
    top.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    top.truncate(TOP);
    s.top = top;
    s
}

/// La scheda; `stored` sono le pagine archiviate in tutto.
pub fn card(l: L, s: &Stats, stored: i64) -> String {
    let title = l.t("admin.overview.trackers_title");
    if s.known == 0 {
        return format!(r#"<section class="card"><h2>{title}</h2><p class="sub">{}</p></section>"#, l.t("admin.overview.trackers_none"));
    }
    let without = s.known - s.with;
    let max = without.max(s.with).max(1) as u64;
    let mut bars = bar_row(l, l.t("admin.overview.trackers_without"), without as u64, max, true);
    bars.push_str(&bar_row(l, l.t("admin.overview.trackers_with"), s.with as u64, max, false));
    let avg = if s.with > 0 { s.total as f64 / s.with as f64 } else { 0.0 };
    let top_max = s.top.first().map_or(1, |t| t.1).max(1) as u64;
    let top: String = s.top.iter().map(|(h, n)| bar_row(l, &esc(h), *n as u64, top_max, false)).collect();
    let top = if top.is_empty() { String::new() } else { format!(r#"<h3>{}</h3><div class="bars">{top}</div>"#, l.t("admin.overview.trackers_top")) };
    format!(
        r#"<section class="card"><h2>{title}</h2><p class="sub">{} {}</p><div class="bars">{bars}</div>{top}</section>"#,
        l.f("admin.overview.trackers_sub", &[("known", &int(s.known as u64, l)), ("total", &int(stored.max(s.known) as u64, l))]),
        l.f("admin.overview.trackers_avg", &[("avg", &dec(avg, 1, l))]),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conteggi_dall_archivio() {
        let dir = std::env::temp_dir().join(format!("scandaglio-tracker-card-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("crawl.db");
        let _ = std::fs::remove_file(&path);
        let c = crate::store::open(&path).unwrap();
        c.execute_batch(
            "INSERT INTO urls(id, url, host, depth, status, origin) VALUES
                (1, 'https://a.it/', 'a.it', 0, 1, NULL), (2, 'https://a.it/b', 'a.it', 0, 1, NULL),
                (3, 'https://b.it/', 'b.it', 0, 1, NULL), (4, 'https://c.it/', 'c.it', 0, 1, NULL),
                (5, 'https://it.wikipedia.org/wiki/X', 'it.wikipedia.org', 0, 1, 'kiwix:wikipedia_it');
             INSERT INTO pages(url_id, final_url, title, description, headings, body, lang, simhash, http_status, fetched_at, trackers, tracker_hosts) VALUES
                (1, 'https://a.it/', 't', '', '', 'x', 'it', 0, 200, 0, 2, 'doubleclick.net google-analytics.com'),
                (2, 'https://a.it/b', 't', '', '', 'x', 'it', 0, 200, 0, 1, 'google-analytics.com'),
                (3, 'https://b.it/', 't', '', '', 'x', 'it', 0, 200, 0, 0, ''),
                (4, 'https://c.it/', 't', '', '', 'x', 'it', 0, 200, 0, -1, ''),
                (5, 'https://it.wikipedia.org/wiki/X', 't', '', '', 'x', 'it', 0, 200, 0, 0, '');",
        )
        .unwrap();
        let s = compute(&c);
        // La pagina del pacchetto offline (5) non conta: i tracker sono una misura del web.
        assert_eq!((s.known, s.with, s.total), (3, 2, 3));
        assert_eq!(s.top, vec![("google-analytics.com".to_string(), 2), ("doubleclick.net".to_string(), 1)]);
        let html = card(L::get("it"), &s, 4);
        assert!(html.contains("google-analytics.com") && html.contains("senza tracker"), "{html}");
        let _ = std::fs::remove_dir_all(dir);
    }
}
