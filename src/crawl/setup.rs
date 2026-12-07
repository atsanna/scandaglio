// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Preparazione di un crawl: stato salvato, semi e siti segnalati.

use super::{CrawlConfig, Crawler, Job};
use crate::store::{DbMsg, UrlRow, ST_QUEUED, ST_STORED};
use crate::urlnorm;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::mpsc::Sender;
use tracing::{info, warn};
use url::Url;

/// La lista dei tracker, se il conteggio è acceso (crawl.count_trackers) e la
/// lista è stata scaricata; altrimenti le pagine restano col conteggio sconosciuto.
fn load_trackers(data: &std::path::Path) -> Option<std::sync::Arc<crate::trackers::List>> {
    if !crate::config::current().crawl.count_trackers {
        return None;
    }
    match crate::trackers::List::load(data) {
        Some(l) => {
            info!("tracker: {} regole dalla lista {}", l.len(), crate::trackers::LIST);
            Some(std::sync::Arc::new(l))
        }
        None => {
            warn!("lista dei tracker assente ({}): conteggio spento, si scarica con `scandaglio liste`", crate::trackers::LIST);
            None
        }
    }
}

/// Costruisce il crawler dallo stato salvato e mette in coda semi e siti segnalati.
pub(crate) fn prepare(
    cfg: CrawlConfig,
    db: Sender<DbMsg>,
    rows: Vec<UrlRow>,
    stored: usize,
    lang_stats: Vec<(String, String, i64)>,
    archive: Option<rusqlite::Connection>,
) -> Crawler {
    let next_id = rows.iter().map(|r| r.id).max().unwrap_or(0) + 1;
    let mut c = Crawler {
        db,
        seen: HashMap::new(),
        fetched_final: HashSet::new(),
        hosts: HashMap::new(),
        suggested: BinaryHeap::new(),
        favored: BinaryHeap::new(),
        normal: BinaryHeap::new(),
        capped: BinaryHeap::new(),
        seq: 0,
        next_id,
        stored,
        stored_by_lang: HashMap::new(),
        refetch: HashSet::new(),
        queued: 0,
        frontier: 0,
        errors: 0,
        renewals: HashMap::new(),
        archive,
        trackers: None,
        cfg,
    };
    c.trackers = load_trackers(&c.cfg.data);

    let suggested_hosts: Vec<String> =
        c.cfg.suggest.iter().filter_map(|s| urlnorm::parse_abs(s)).map(|u| urlnorm::host_key(&u)).collect();
    for h in suggested_hosts {
        c.host_mut(&h).suggested = true;
    }
    for (host, lang, n) in lang_stats {
        if lang.is_empty() {
            continue;
        }
        *c.stored_by_lang.entry(lang.clone()).or_default() += n as usize;
        *c.host_mut(&host).lang_counts.entry(lang).or_default() += n as u32;
    }
    let resumed = !rows.is_empty();
    let mut row_status: HashMap<i64, i64> = HashMap::new();
    for r in rows {
        row_status.insert(r.id, r.status);
        c.seen.insert(r.url.clone(), r.id);
        // Pagina di un pacchetto Kiwix: nota (un link non la riscarica), fuori dai conti del sito.
        if r.external {
            c.fetched_final.insert(r.url);
            continue;
        }
        let Ok(url) = Url::parse(&r.url) else { continue };
        let host = urlnorm::host_key(&url);
        c.host_mut(&host).known += 1;
        if c.host_mut(&host).lang_guess.is_none() {
            c.host_mut(&host).lang_guess = urlnorm::guess_lang(&url);
        }
        if r.status == ST_QUEUED {
            c.frontier += 1;
            // In aggiornamento la frontiera resta ferma: solo ricontrolli e feed.
            if c.cfg.refresh.is_some() {
                continue;
            }
            c.enqueue(Job::new(r.id, url, r.depth), &host);
        } else {
            c.fetched_final.insert(r.url);
            c.host_mut(&host).taken += 1;
        }
    }
    c.renew_stuck();
    let seeds = std::mem::take(&mut c.cfg.seeds);
    for s in &seeds {
        match urlnorm::parse_abs(s) {
            Some(u) => {
                c.add_url(u, 0, true, None);
            }
            None => warn!("seme non valido: {s}"),
        }
    }
    // Siti segnalati: il sito passa in testa, la pagina segnalata si riscarica.
    let suggest = std::mem::take(&mut c.cfg.suggest);
    let mut suggested_ok = 0;
    for s in &suggest {
        let Some(u) = urlnorm::parse_abs(s) else {
            warn!("sito segnalato non valido: {s}");
            continue;
        };
        suggested_ok += 1;
        let status = c.seen.get(u.as_str()).map(|id| row_status.get(id).copied().unwrap_or(ST_QUEUED));
        c.push_suggested(u, status);
    }
    if resumed {
        info!("ripresa: {} pagine già archiviate, {} URL in coda", c.stored, c.queued);
    }
    if suggested_ok > 0 {
        info!("siti segnalati: {suggested_ok}, visitati per primi");
    }
    info!(
        "avvio: obiettivo {} pagine, massimo {} per host, {} richieste in parallelo",
        c.cfg.max_pages, c.cfg.max_per_host, c.cfg.concurrency
    );
    if c.cfg.max_lang_share < 1.0 {
        info!("quota per lingua: al massimo il {:.0}% delle pagine", c.cfg.max_lang_share * 100.0);
    }
    if !c.cfg.favor_langs.is_empty() {
        info!("lingue favorite: {}", c.cfg.favor_langs.join(", "));
    }
    c
}

impl Crawler {
    /// Indirizzi in coda di siti che si sono riempiti durante la ripresa: passano
    /// dal rinnovo (restano solo quelli abbastanza recenti da sostituire una pagina).
    fn renew_stuck(&mut self) {
        let full: Vec<String> =
            self.hosts.iter().filter(|(_, h)| h.taken >= self.cfg.max_per_host && !h.queue.is_empty()).map(|(k, _)| k.clone()).collect();
        for host in full {
            self.renew_queue(&host);
        }
    }

    /// Una pagina segnalata: il sito passa in testa e la pagina si scarica (o si
    /// riscarica se è già in archivio). `status`: stato nell'archivio, se c'è.
    pub(crate) fn push_suggested(&mut self, u: Url, status: Option<i64>) {
        let host = urlnorm::host_key(&u);
        self.host_mut(&host).suggested = true;
        let Some(&id) = self.seen.get(u.as_str()) else {
            self.add_url(u, 0, true, None);
            return;
        };
        let status = status.unwrap_or(ST_QUEUED);
        if status == ST_QUEUED && !self.fetched_final.contains(u.as_str()) {
            // Già in coda nell'archivio: se manca dalla coda in memoria (scartata
            // perché piena, o mai caricata), la pagina segnalata va in testa.
            let h = self.host_mut(&host);
            h.dead = false;
            if !h.queue.iter().any(|j| j.id == id) {
                h.queue.push_front(Job::new(id, u, 0));
                self.queued += 1;
            }
            self.schedule(&host);
            return;
        }
        if status == ST_STORED {
            self.refetch.insert(id);
        }
        self.fetched_final.remove(u.as_str());
        let max_per_host = self.cfg.max_per_host;
        let h = self.host_mut(&host);
        // Un posto libero c'è sempre per la pagina segnalata, anche a sito pieno.
        h.taken = h.taken.min(max_per_host.saturating_sub(1));
        h.dead = false;
        h.queue.push_front(Job::new(id, u, 0));
        self.queued += 1;
        self.schedule(&host);
    }
}

/// Un crawler sopra l'archivio `path`, per le prove.
#[cfg(test)]
pub(crate) fn test_crawler(path: &std::path::Path, max_per_host: usize) -> (Crawler, std::sync::mpsc::Receiver<DbMsg>) {
    let conn = crate::store::open(path).unwrap();
    let (rows, stored) = crate::store::load_state(&conn).unwrap();
    let (tx, rx) = std::sync::mpsc::channel();
    let cfg = CrawlConfig {
        data: path.parent().unwrap().to_path_buf(),
        seeds: vec![],
        max_pages: 1000,
        max_per_host,
        concurrency: 1,
        delay: std::time::Duration::from_secs(1),
        max_depth: 3,
        max_lang_share: 1.0,
        favor_langs: vec![],
        suggest: vec![],
        refresh: None,
    };
    (prepare(cfg, tx, rows, stored, vec![], Some(conn)), rx)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn voci_dei_feed_subito_dopo_la_pagina_segnalata() {
        let dir = std::env::temp_dir().join(format!("scandaglio-feed-coda-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("crawl.db");
        let _ = std::fs::remove_file(&path);
        let (mut c, _rx) = test_crawler(&path, 10);
        let u = |s: &str| Url::parse(s).unwrap();
        c.push_suggested(u("https://a.it/"), None);
        c.add_link(u("https://a.it/2026/01/01/dalla-sitemap"), 1, None);
        let items = vec![
            (u("https://a.it/notizia-nuova"), Some(1_796_000_000)),
            (u("https://a.it/notizia-di-ieri"), Some(1_795_900_000)),
            (u("https://altro.it/fuori"), None),
            (u("https://a.it/2026/01/01/dalla-sitemap"), None),
        ];
        assert_eq!(c.add_first("a.it", items, 1), 2, "solo le voci nuove dello stesso sito");
        let order: Vec<&str> = c.hosts["a.it"].queue.iter().map(|j| j.url.path()).collect();
        assert_eq!(order, vec!["/", "/notizia-nuova", "/notizia-di-ieri", "/2026/01/01/dalla-sitemap"]);
        assert_eq!(c.queued, 4);
    }
}
