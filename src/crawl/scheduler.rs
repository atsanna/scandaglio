//! Scelta del prossimo sito da visitare: code, quote per lingua, siti segnalati.

use super::host::{HostState, Lane, ReadyHeap, RobotsState};
use super::{Crawler, Job};
use crate::store::DbMsg;
use crate::urlnorm;
use std::cmp::Reverse;
use std::collections::{HashMap, VecDeque};
use tokio::time::{Duration, Instant};
use url::Url;

impl Crawler {
    pub(crate) fn host_mut(&mut self, host: &str) -> &mut HostState {
        let delay = self.cfg.delay;
        self.hosts.entry(host.to_string()).or_insert_with(|| HostState {
            queue: VecDeque::new(),
            robots: RobotsState::Unknown,
            next_at: Instant::now(),
            delay,
            taken: 0,
            busy: false,
            scheduled: false,
            dead: false,
            lang_guess: None,
            lang_counts: HashMap::new(),
            known: 0,
            suggested: false,
        })
    }

    pub(crate) fn heap_mut(&mut self, lane: Lane) -> &mut ReadyHeap {
        match lane {
            Lane::Suggested => &mut self.suggested,
            Lane::Favored => &mut self.favored,
            Lane::Normal => &mut self.normal,
            Lane::Capped => &mut self.capped,
        }
    }

    pub(crate) fn heaps_empty(&self) -> bool {
        self.suggested.is_empty() && self.favored.is_empty() && self.normal.is_empty() && self.capped.is_empty()
    }

    pub(crate) fn next_ready_at(&self) -> Option<Instant> {
        [&self.suggested, &self.favored, &self.normal, &self.capped]
            .iter()
            .filter_map(|h| h.peek().map(|Reverse((at, _, _))| *at))
            .min()
    }

    /// La lingua del sito ha già superato la sua quota?
    pub(crate) fn over_cap(&self, host: &str) -> bool {
        if self.cfg.max_lang_share >= 1.0 || self.stored < crate::config::current().crawl.lang_quota_warmup {
            return false;
        }
        let Some(h) = self.hosts.get(host) else { return false };
        if h.suggested {
            return false;
        }
        let Some(lang) = h.lang() else { return false };
        let n = self.stored_by_lang.get(lang).copied().unwrap_or(0) as f64;
        n >= self.cfg.max_lang_share * self.stored as f64
    }

    /// Prossimo sito da visitare fra quelli pronti, rispettando quote e preferenze.
    /// Con `only_suggested` (limite di pagine raggiunto) solo i siti segnalati.
    pub(crate) fn pick(&mut self, now: Instant, only_suggested: bool) -> Option<String> {
        let ready = |h: &ReadyHeap| h.peek().is_some_and(|Reverse((at, _, _))| *at <= now);
        if ready(&self.suggested) {
            return self.suggested.pop().map(|Reverse((_, _, h))| h);
        }
        if only_suggested {
            return None;
        }
        // Un sito messo da parte per quota, la cui lingua è tornata sotto la soglia.
        if ready(&self.capped) {
            let host = self.capped.peek().map(|Reverse((_, _, h))| h.clone()).unwrap();
            if !self.over_cap(&host) {
                self.capped.pop();
                return Some(host);
            }
        }
        for lane in [Lane::Favored, Lane::Normal] {
            while ready(self.heap_mut(lane)) {
                let Reverse((at, seq, host)) = self.heap_mut(lane).pop().unwrap();
                if self.over_cap(&host) {
                    self.heap_mut(Lane::Capped).push(Reverse((at, seq, host)));
                    continue;
                }
                return Some(host);
            }
        }
        // Lingue oltre la quota: solo se nient'altro sarà pronto a breve.
        let soon = now + Duration::from_millis(500);
        let other_soon = [&self.favored, &self.normal]
            .iter()
            .any(|h| h.peek().is_some_and(|Reverse((at, _, _))| *at <= soon));
        if ready(&self.capped) && !other_soon {
            return self.capped.pop().map(|Reverse((_, _, h))| h);
        }
        None
    }

    /// Mette l'host nella coda dei pronti, se ha lavoro da fare.
    pub(crate) fn schedule(&mut self, host: &str) {
        let max_per_host = self.cfg.max_per_host;
        let Some(h) = self.hosts.get_mut(host) else { return };
        if h.scheduled || h.busy || h.dead || h.queue.is_empty() || h.taken >= max_per_host {
            return;
        }
        h.scheduled = true;
        let at = h.next_at;
        let lane = if h.suggested {
            Lane::Suggested
        } else if h.lang().is_some_and(|l| self.cfg.favor_langs.iter().any(|f| f == l)) {
            Lane::Favored
        } else {
            Lane::Normal
        };
        self.seq += 1;
        let entry = Reverse((at, self.seq, host.to_string()));
        self.heap_mut(lane).push(entry);
    }

    /// Registra un URL; lo mette in coda se c'è posto. Restituisce il suo id.
    pub(crate) fn add_url(&mut self, url: Url, depth: u32, enqueue: bool, src_lang: Option<&str>) -> i64 {
        if let Some(&id) = self.seen.get(url.as_str()) {
            return id;
        }
        let id = self.next_id;
        self.next_id += 1;
        let host = urlnorm::host_key(&url);
        self.seen.insert(url.as_str().to_string(), id);
        let _ = self.db.send(DbMsg::Url { id, url: url.as_str().to_string(), host: host.clone(), depth });
        self.frontier += 1;
        let h = self.host_mut(&host);
        h.known += 1;
        if h.lang_guess.is_none() {
            h.lang_guess = urlnorm::guess_lang(&url).or_else(|| src_lang.filter(|l| !l.is_empty()).map(String::from));
        }
        if enqueue {
            self.enqueue(Job { id, url, depth, refresh: None }, &host);
        }
        id
    }

    /// Registra un URL trovato in un link o in una sitemap, se il sito non ne
    /// conosce già abbastanza (crawl.queue_per_host oltre a max_per_host).
    /// Restituisce l'id, o None se l'indirizzo è stato scartato.
    pub(crate) fn add_link(&mut self, url: Url, depth: u32, src_lang: Option<&str>) -> Option<i64> {
        if let Some(&id) = self.seen.get(url.as_str()) {
            return Some(id);
        }
        let cfg = crate::config::current();
        let limit = self.cfg.max_per_host + cfg.crawl.queue_per_host;
        let host = urlnorm::host_key(&url);
        let h = self.hosts.get(&host);
        if h.is_some_and(|h| h.known >= limit || h.dead) {
            return None;
        }
        // Pagine con una data troppo vecchia nell'indirizzo (crawl.max_age_days).
        if super::recent::too_old(super::recent::url_date(&url)) {
            return None;
        }
        // Limite totale della coda (crawl.max_frontier), salvo i siti segnalati.
        if self.frontier >= cfg.crawl.max_frontier && !h.is_some_and(|h| h.suggested) {
            return None;
        }
        Some(self.add_url(url, depth, true, src_lang))
    }

    pub(crate) fn enqueue(&mut self, job: Job, host: &str) {
        let cap = crate::config::current().crawl.queue_per_host;
        let max_per_host = self.cfg.max_per_host;
        let h = self.host_mut(host);
        if h.dead || h.taken >= max_per_host || h.queue.len() >= cap {
            return;
        }
        // Le pagine con una data nell'indirizzo passano davanti a quelle più vecchie
        // (crawl.prefer_recent); quelle senza data restano nel loro ordine.
        let date = if crate::config::current().crawl.prefer_recent { super::recent::url_date(&job.url) } else { None };
        match date.and_then(|d| h.queue.iter().position(|j| super::recent::url_date(&j.url).is_some_and(|x| x < d))) {
            Some(pos) => h.queue.insert(pos, job),
            None => h.queue.push_back(job),
        }
        self.queued += 1;
        self.schedule(host);
    }

    pub(crate) fn finish_host(&mut self, host: &str) {
        if let Some(h) = self.hosts.get_mut(host) {
            h.busy = false;
            h.next_at = Instant::now() + h.delay;
        }
        self.schedule(host);
    }
}
