// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Rinnovo dei siti pieni (crawl.renew_full_sites, solo con crawl.prefer_recent).
//! Un sito che ha già max_per_host pagine accetta una pagina nuova solo se la
//! sua data (sitemap, feed, indirizzo, poi data di pubblicazione trovata nella
//! pagina) è più recente, di almeno crawl.renew_min_gap_days giorni, della sua
//! pagina datata più vecchia. Archiviata la nuova, il thread di scrittura toglie
//! dall'archivio la pagina datata più vecchia del sito: le pagine restano al più
//! max_per_host. Le pagine senza data non si tolgono mai (non si sa se sono
//! vecchie: home page, sezioni, pagine sempre valide).

use super::{Crawler, Job};
use crate::store::DbMsg;
use anyhow::Result;
use rusqlite::{params, Connection, Transaction};
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use url::Url;

/// Motivo della rimozione, scritto nell'archivio (tradotto dall'amministrazione).
pub(crate) const REPLACED: &str = "sostituita da una più recente";

/// Data di una pagina archiviata: quella di pubblicazione trovata nella pagina,
/// altrimenti quella scritta nell'indirizzo.
pub(crate) fn page_date(published: i64, url: &str) -> Option<i64> {
    if published > 0 {
        return Some(published);
    }
    Url::parse(url).ok().and_then(|u| super::recent::url_date(&u))
}

/// Pagine archiviate di un sito, con la loro data se nota: (id, data).
pub(crate) fn archived(conn: &Connection, host: &str) -> Result<Vec<(i64, Option<i64>)>> {
    let mut st = conn.prepare_cached(
        "SELECT p.url_id, p.published, u.url FROM pages p JOIN urls u ON u.id = p.url_id WHERE u.host = ?1",
    )?;
    let rows = st.query_map(params![host], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, String>(2)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (id, published, url) = row?;
        out.push((id, page_date(published, &url)));
    }
    Ok(out)
}

/// Regola di ammissione: una pagina con data `date` entra in un sito pieno la
/// cui pagina datata più vecchia ha data `oldest` solo se è più recente di
/// almeno `gap` secondi (e comunque strettamente più recente). Senza una delle
/// due date non entra.
pub(crate) fn admits(date: Option<i64>, oldest: Option<i64>, gap: i64) -> bool {
    matches!((date, oldest), (Some(d), Some(o)) if d > o && d >= o.saturating_add(gap))
}

/// La pagina da togliere: la più vecchia fra quelle con una data (a parità di
/// data, quella con l'id più basso, cioè scoperta prima). Restituisce (id, data).
pub(crate) fn victim(pages: &[(i64, Option<i64>)]) -> Option<(i64, i64)> {
    pages.iter().filter_map(|&(id, d)| d.map(|d| (d, id))).min().map(|(d, id)| (id, d))
}

/// Nel thread di scrittura, dopo l'archiviazione della pagina `id` (con data
/// `date`) del sito `host`: se le pagine del sito superano `cap`, toglie quella
/// datata più vecchia, che può essere anche la nuova se nel frattempo è arrivato
/// di meglio. Restituisce l'id della pagina tolta.
pub(crate) fn evict(tx: &Transaction, id: i64, host: &str, date: i64, cap: usize) -> Result<Option<i64>> {
    let mut pages = archived(tx, host)?;
    if pages.len() <= cap {
        return Ok(None);
    }
    // La data della nuova è quella con cui è stata ammessa, se la pagina non ne ha una sua.
    for p in pages.iter_mut().filter(|p| p.0 == id && p.1.is_none()) {
        p.1 = Some(date);
    }
    let Some((out, _)) = victim(&pages) else { return Ok(None) };
    crate::cleanup::remove_page(tx, out, REPLACED)?;
    Ok(Some(out))
}

/// Stato del rinnovo di un sito pieno durante un crawl.
#[derive(Default)]
pub(crate) struct Renewal {
    /// Date delle pagine archiviate che ne hanno una (la più vecchia in cima).
    dates: BinaryHeap<Reverse<i64>>,
    /// Pagine archiviate del sito.
    archived: usize,
    /// Candidate in attesa, la più recente per prima.
    pending: Vec<Job>,
    /// Sostituzioni già tentate in questo crawl.
    tried: usize,
}

impl Renewal {
    pub(crate) fn from_pages(pages: &[(i64, Option<i64>)]) -> Self {
        Renewal { dates: pages.iter().filter_map(|p| p.1.map(Reverse)).collect(), archived: pages.len(), ..Default::default() }
    }

    /// Data della pagina datata più vecchia.
    pub(crate) fn oldest(&self) -> Option<i64> {
        self.dates.peek().map(|Reverse(d)| *d)
    }

    pub(crate) fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Indirizzo della prossima candidata (per leggere il robots.txt del sito).
    pub(crate) fn first_url(&self) -> Option<Url> {
        self.pending.first().map(|j| j.url.clone())
    }

    /// Toglie tutte le candidate (sito irraggiungibile); restituisce quante erano.
    pub(crate) fn clear(&mut self) -> usize {
        std::mem::take(&mut self.pending).len()
    }

    /// Posto fra le candidate per una pagina con questa data: le candidate sono al
    /// più quante il sito può ancora tentare (`budget` meno i tentativi fatti), le
    /// più recenti. Restituisce la posizione, se c'è posto.
    fn slot(&self, date: i64, budget: usize) -> Option<usize> {
        let room = budget.saturating_sub(self.tried);
        let pos = self.pending.iter().position(|j| j.date.is_none_or(|d| d < date)).unwrap_or(self.pending.len());
        (pos < room).then_some(pos)
    }

    /// Aggiunge una candidata, se c'è posto (vedi `slot`). Vero se è entrata.
    fn offer(&mut self, mut job: Job, date: i64, budget: usize) -> bool {
        let room = budget.saturating_sub(self.tried);
        let Some(pos) = self.slot(date, budget) else { return false };
        job.date = Some(date);
        job.renew = true;
        self.pending.insert(pos, job);
        self.pending.truncate(room);
        true
    }

    /// Prossima candidata ancora ammessa (la più recente). Le candidate superate
    /// nel frattempo si scartano: `dropped` conta quante.
    pub(crate) fn next(&mut self, gap: i64, dropped: &mut usize) -> Option<Job> {
        while !self.pending.is_empty() {
            let job = self.pending.remove(0);
            if admits(job.date, self.oldest(), gap) {
                self.tried += 1;
                return Some(job);
            }
            *dropped += 1;
        }
        None
    }

    /// Una pagina con data `date` è stata archiviata: se il sito era pieno, la
    /// più vecchia esce (come farà il thread di scrittura).
    fn stored(&mut self, date: i64, cap: usize) {
        self.dates.push(Reverse(date));
        if self.archived >= cap {
            self.dates.pop();
        } else {
            self.archived += 1;
        }
    }
}

/// Impostazioni del rinnovo, se è attivo: (distanza minima in secondi, tentativi per sito).
fn settings() -> Option<(i64, usize)> {
    let c = &crate::config::current().crawl;
    (c.prefer_recent && c.renew_full_sites && c.renew_per_host > 0).then(|| (c.renew_min_gap_days as i64 * 86_400, c.renew_per_host))
}

impl Crawler {
    /// Il sito ha già tutte le pagine che gli spettano?
    pub(crate) fn host_full(&self, host: &str) -> bool {
        self.hosts.get(host).is_some_and(|h| h.taken >= self.cfg.max_per_host)
    }

    /// Stato del rinnovo del sito, letto dall'archivio la prima volta.
    fn renewal(&mut self, host: &str) -> &mut Renewal {
        if !self.renewals.contains_key(host) {
            let pages = match &self.archive {
                Some(conn) => archived(conn, host).unwrap_or_else(|e| {
                    tracing::warn!("rinnovo di {host}: archivio non letto: {e}");
                    vec![]
                }),
                None => vec![],
            };
            self.renewals.insert(host.to_string(), Renewal::from_pages(&pages));
        }
        self.renewals.get_mut(host).unwrap()
    }

    /// Una pagina con questa data può entrare nel sito pieno `host`?
    pub(crate) fn renew_admits(&mut self, host: &str, date: Option<i64>) -> bool {
        let Some((gap, _)) = settings() else { return false };
        if date.is_none() {
            return false;
        }
        admits(date, self.renewal(host).oldest(), gap)
    }

    /// Un indirizzo con questa data entrerebbe fra le candidate del sito pieno
    /// `host`? Serve a non registrare indirizzi che verrebbero subito scartati.
    pub(crate) fn renew_wanted(&mut self, host: &str, date: Option<i64>) -> bool {
        let Some((_, budget)) = settings() else { return false };
        match date {
            Some(d) if self.renew_admits(host, date) => self.renewal(host).slot(d, budget).is_some(),
            _ => false,
        }
    }

    /// Propone una pagina per un sito pieno: entra fra le candidate se la sua data
    /// è ammessa e se è fra le più recenti che il sito può ancora tentare.
    pub(crate) fn offer_renewal(&mut self, job: Job, host: &str) {
        let Some((_, budget)) = settings() else { return };
        let date = job.hint_date();
        if !self.renew_admits(host, date) {
            return;
        }
        let r = self.renewal(host);
        let before = r.pending.len();
        // Oltre il numero di tentativi, la candidata meno recente esce.
        if !r.offer(job, date.unwrap_or_default(), budget) {
            return;
        }
        let after = r.pending.len();
        self.queued = self.queued + after - before;
        self.schedule(host);
    }

    /// Il sito si è riempito: la sua coda si svuota e ogni indirizzo passa dal
    /// rinnovo (senza rinnovo, o se non è abbastanza recente, si scarta come prima).
    pub(crate) fn renew_queue(&mut self, host: &str) {
        let Some(h) = self.hosts.get_mut(host) else { return };
        let jobs = std::mem::take(&mut h.queue);
        self.queued -= jobs.len();
        for job in jobs {
            self.offer_renewal(job, host);
        }
    }

    /// Prossima sostituzione da tentare per il sito, se ce n'è una.
    pub(crate) fn next_renewal(&mut self, host: &str) -> Option<Job> {
        let gap = settings().map_or(0, |s| s.0);
        let r = self.renewals.get_mut(host)?;
        let mut dropped = 0;
        let job = r.next(gap, &mut dropped);
        self.queued -= dropped + usize::from(job.is_some());
        job
    }

    /// La sostituzione `id` del sito `host` è stata archiviata con data `date`:
    /// il thread di scrittura toglie la pagina datata più vecchia del sito.
    pub(crate) fn renewed(&mut self, host: &str, id: i64, date: i64) {
        let cap = self.cfg.max_per_host;
        self.renewal(host).stored(date, cap);
        let _ = self.db.send(DbMsg::Renew { id, host: host.to_string(), date, cap });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: i64 = 86_400;

    #[test]
    fn regola_di_ammissione() {
        let y2014 = 1_406_678_400; // 30 luglio 2014
        assert!(admits(Some(y2014 + 40 * DAY), Some(y2014), 30 * DAY));
        assert!(!admits(Some(y2014 + 10 * DAY), Some(y2014), 30 * DAY), "troppo vicina alla più vecchia");
        assert!(!admits(Some(y2014), Some(y2014), 0), "stessa data: non più recente");
        assert!(admits(Some(y2014 + 1), Some(y2014), 0));
        assert!(!admits(None, Some(y2014), 0), "senza data non entra");
        assert!(!admits(Some(y2014), None, 0), "sito senza pagine datate: niente da sostituire");
    }

    #[test]
    fn scelta_della_pagina_da_togliere() {
        // Le pagine senza data non si toccano; a parità di data esce l'id più basso.
        let pages = [(1, None), (2, Some(500)), (3, Some(100)), (4, Some(100)), (5, None)];
        assert_eq!(victim(&pages), Some((3, 100)));
        assert_eq!(victim(&[(1, None), (2, None)]), None);
        assert_eq!(page_date(0, "https://a.it/cronaca/2014/07/30/news/x"), super::super::recent::url_date(&Url::parse("https://a.it/2014/07/30/").unwrap()));
        assert_eq!(page_date(42, "https://a.it/2014/07/30/x"), Some(42));
        assert_eq!(page_date(0, "https://a.it/chi-siamo"), None);
    }

    #[test]
    fn candidate_piu_recenti_entro_i_tentativi() {
        let mut r = Renewal::from_pages(&[(1, Some(100)), (2, Some(200)), (3, None)]);
        assert_eq!(r.oldest(), Some(100));
        let job = |id: i64| Job::new(id, Url::parse(&format!("https://a.it/{id}")).unwrap(), 1);
        assert!(r.offer(job(10), 300, 2));
        assert!(r.offer(job(11), 500, 2));
        assert!(!r.offer(job(12), 250, 2), "meno recente delle due già in attesa");
        assert!(r.offer(job(13), 400, 2));
        assert_eq!(r.pending.iter().map(|j| j.id).collect::<Vec<_>>(), vec![11, 13]);
        let mut dropped = 0;
        let first = r.next(0, &mut dropped).unwrap();
        assert_eq!((first.id, first.renew, dropped), (11, true, 0));
        // Archiviata la prima, la più vecchia (100) esce: ora la più vecchia è 200.
        r.stored(500, 3);
        assert_eq!(r.oldest(), Some(200));
        // Con una distanza minima di 250 la candidata del 400 non basta più.
        assert!(r.next(250, &mut dropped).is_none());
        assert_eq!(dropped, 1);
        // Resta un solo tentativo: delle due candidate rimane la più recente.
        assert!(r.offer(job(14), 900, 2) && r.offer(job(15), 950, 2));
        assert_eq!(r.pending.iter().map(|j| j.id).collect::<Vec<_>>(), vec![15]);
    }

    fn archive() -> (std::path::PathBuf, Connection) {
        let dir = std::env::temp_dir().join(format!("scandaglio-rinnovo-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("crawl.db");
        let _ = std::fs::remove_file(&path);
        let c = crate::store::open(&path).unwrap();
        // Tre pagine di a.it: due articoli del 2014 (uno con data di pubblicazione) e la home.
        c.execute_batch(
            "INSERT INTO urls(id, url, host, depth, status) VALUES
                (1, 'https://a.it/', 'a.it', 0, 1),
                (2, 'https://a.it/cronaca/2014/07/30/news/uno', 'a.it', 1, 1),
                (3, 'https://a.it/articolo-due', 'a.it', 1, 1),
                (4, 'https://b.it/2010/01/01/x', 'b.it', 1, 1);
             INSERT INTO pages(url_id, final_url, title, description, headings, body, lang, simhash, http_status, fetched_at, published)
             VALUES (1, 'https://a.it/', 't', '', '', 'x', 'it', 0, 200, 0, 0),
                    (2, 'https://a.it/cronaca/2014/07/30/news/uno', 't', '', '', 'x', 'it', 0, 200, 0, 0),
                    (3, 'https://a.it/articolo-due', 't', '', '', 'x', 'it', 0, 200, 0, 1400000000),
                    (4, 'https://b.it/2010/01/01/x', 't', '', '', 'x', 'it', 0, 200, 0, 0);",
        )
        .unwrap();
        (path, c)
    }

    #[test]
    fn togliere_la_piu_vecchia_nell_archivio() {
        let (_, mut c) = archive();
        let pages = archived(&c, "a.it").unwrap();
        assert_eq!(pages.len(), 3);
        assert_eq!(victim(&pages).map(|v| v.0), Some(3), "la pubblicazione del 2014-05 è più vecchia del 30 luglio");
        // Arriva un articolo nuovo: con il limite a 3 esce l'articolo datato più vecchio.
        c.execute_batch(
            "INSERT INTO urls(id, url, host, depth, status) VALUES (5, 'https://a.it/nuovo', 'a.it', 1, 1);
             INSERT INTO pages(url_id, final_url, title, description, headings, body, lang, simhash, http_status, fetched_at)
             VALUES (5, 'https://a.it/nuovo', 't', '', '', 'x', 'it', 0, 200, 0);",
        )
        .unwrap();
        let tx = c.transaction().unwrap();
        assert_eq!(evict(&tx, 5, "a.it", 1_790_000_000, 3).unwrap(), Some(3));
        // Sotto il limite non esce nulla; la home (senza data) resta sempre.
        assert_eq!(evict(&tx, 5, "a.it", 1_790_000_000, 3).unwrap(), None);
        let left: Vec<i64> = tx.prepare("SELECT url_id FROM pages p JOIN urls u ON u.id = p.url_id WHERE u.host = 'a.it' ORDER BY url_id").unwrap()
            .query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        assert_eq!(left, vec![1, 2, 5]);
        let (status, reason): (i64, String) = tx
            .query_row("SELECT u.status, r.reason FROM urls u JOIN removed r ON r.url = u.url WHERE u.id = 3", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((status, reason.as_str()), (crate::store::ST_GONE, REPLACED));
        // Se la nuova è la più vecchia di tutte, esce lei.
        assert_eq!(evict(&tx, 5, "a.it", 1_000_000_000, 2).unwrap(), Some(5));
    }

    #[test]
    fn sito_pieno_accetta_solo_pagine_piu_recenti() {
        let (path, _c) = archive();
        let (mut c, _rx) = super::super::setup::test_crawler(&path, 3);
        assert!(c.host_full("a.it"));
        let u = |s: &str| Url::parse(s).unwrap();
        // Più vecchia della più vecchia (maggio 2014): scartata.
        assert!(c.add_link(u("https://a.it/2013/01/01/vecchia"), 1, None).is_none());
        // Senza data: scartata (non si sa se è più recente).
        assert!(c.add_link(u("https://a.it/senza-data"), 1, None).is_none());
        // Più recente: entra fra le candidate e il sito torna in coda.
        assert!(c.add_link(u("https://a.it/2026/12/01/nuova"), 1, None).is_some());
        assert!(c.renewals["a.it"].has_pending());
        assert_eq!(c.queued, 1);
        let job = c.next_renewal("a.it").unwrap();
        assert!(job.renew && job.url.path().contains("2026"));
        assert_eq!(c.queued, 0);
        // Un sito non pieno non passa dal rinnovo.
        assert!(!c.host_full("b.it"));
    }
}
