//! Preparazione di un crawl: stato salvato, semi e siti segnalati.

use super::{CrawlConfig, Crawler, Job};
use crate::store::{DbMsg, UrlRow, ST_QUEUED, ST_STORED};
use crate::urlnorm;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::mpsc::Sender;
use tracing::{info, warn};
use url::Url;

/// Costruisce il crawler dallo stato salvato e mette in coda semi e siti segnalati.
pub(crate) fn prepare(
    cfg: CrawlConfig,
    db: Sender<DbMsg>,
    rows: Vec<UrlRow>,
    stored: usize,
    lang_stats: Vec<(String, String, i64)>,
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
        cfg,
    };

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
            c.enqueue(Job { id: r.id, url, depth: r.depth, refresh: None }, &host);
        } else {
            c.fetched_final.insert(r.url);
            c.host_mut(&host).taken += 1;
        }
    }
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
                h.queue.push_front(Job { id, url: u, depth: 0, refresh: None });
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
        h.queue.push_front(Job { id, url: u, depth: 0, refresh: None });
        self.queued += 1;
        self.schedule(&host);
    }
}
