// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Renewal of full sites (crawl.renew_full_sites, only with crawl.prefer_recent).
//! A site that already has max_per_host pages accepts a new page only if its
//! date (sitemap, feed, address, then the publication date found in the page)
//! is newer, by at least crawl.renew_min_gap_days days, than its oldest dated
//! page. Once the new one is stored, the writer thread removes the site's
//! oldest dated page from the store: pages stay at most max_per_host. Pages
//! without a date are never removed (it is unknown whether they are old: home
//! page, sections, evergreen pages).

use super::{Crawler, Job};
use crate::store::DbMsg;
use anyhow::Result;
use rusqlite::{params, Connection, Transaction};
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use url::Url;

/// Removal reason, written to the store (translated by the admin panel).
pub(crate) const REPLACED: &str = "sostituita da una più recente";

/// Date of a stored page: the publication date found in the page, otherwise
/// the one written in the address.
pub(crate) fn page_date(published: i64, url: &str) -> Option<i64> {
    if published > 0 {
        return Some(published);
    }
    Url::parse(url).ok().and_then(|u| super::recent::url_date(&u))
}

/// Stored pages of a site, with their date if known: (id, date).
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

/// Admission rule: a page with date `date` enters a full site whose oldest
/// dated page has date `oldest` only if it is newer by at least `gap` seconds
/// (and in any case strictly newer). Without either date it does not enter.
pub(crate) fn admits(date: Option<i64>, oldest: Option<i64>, gap: i64) -> bool {
    matches!((date, oldest), (Some(d), Some(o)) if d > o && d >= o.saturating_add(gap))
}

/// The page to remove: the oldest among those with a date (on equal dates,
/// the one with the lowest id, i.e. discovered first). Returns (id, date).
pub(crate) fn victim(pages: &[(i64, Option<i64>)]) -> Option<(i64, i64)> {
    pages.iter().filter_map(|&(id, d)| d.map(|d| (d, id))).min().map(|(d, id)| (id, d))
}

/// In the writer thread, after storing page `id` (with date `date`) of site
/// `host`: if the site's pages exceed `cap`, removes the oldest dated one,
/// which may even be the new one if something better arrived meanwhile.
/// Returns the id of the removed page.
pub(crate) fn evict(tx: &Transaction, id: i64, host: &str, date: i64, cap: usize) -> Result<Option<i64>> {
    let mut pages = archived(tx, host)?;
    if pages.len() <= cap {
        return Ok(None);
    }
    // The new page's date is the one it was admitted with, if the page has none of its own.
    for p in pages.iter_mut().filter(|p| p.0 == id && p.1.is_none()) {
        p.1 = Some(date);
    }
    let Some((out, _)) = victim(&pages) else { return Ok(None) };
    crate::cleanup::remove_page(tx, out, REPLACED)?;
    Ok(Some(out))
}

/// Renewal state of a full site during a crawl.
#[derive(Default)]
pub(crate) struct Renewal {
    /// Dates of the stored pages that have one (oldest on top).
    dates: BinaryHeap<Reverse<i64>>,
    /// Stored pages of the site.
    archived: usize,
    /// Pending candidates, newest first.
    pending: Vec<Job>,
    /// Replacements already attempted in this crawl.
    tried: usize,
}

impl Renewal {
    pub(crate) fn from_pages(pages: &[(i64, Option<i64>)]) -> Self {
        Renewal { dates: pages.iter().filter_map(|p| p.1.map(Reverse)).collect(), archived: pages.len(), ..Default::default() }
    }

    /// Date of the oldest dated page.
    pub(crate) fn oldest(&self) -> Option<i64> {
        self.dates.peek().map(|Reverse(d)| *d)
    }

    pub(crate) fn has_pending(&self) -> bool {
        !self.pending.is_empty()
    }

    /// Address of the next candidate (to read the site's robots.txt).
    pub(crate) fn first_url(&self) -> Option<Url> {
        self.pending.first().map(|j| j.url.clone())
    }

    /// Removes all candidates (site unreachable); returns how many there were.
    pub(crate) fn clear(&mut self) -> usize {
        std::mem::take(&mut self.pending).len()
    }

    /// Slot among the candidates for a page with this date: candidates are at
    /// most as many as the site can still attempt (`budget` minus attempts made),
    /// the newest ones. Returns the position, if there is room.
    fn slot(&self, date: i64, budget: usize) -> Option<usize> {
        let room = budget.saturating_sub(self.tried);
        let pos = self.pending.iter().position(|j| j.date.is_none_or(|d| d < date)).unwrap_or(self.pending.len());
        (pos < room).then_some(pos)
    }

    /// Adds a candidate, if there is room (see `slot`). True if it got in.
    fn offer(&mut self, mut job: Job, date: i64, budget: usize) -> bool {
        let room = budget.saturating_sub(self.tried);
        let Some(pos) = self.slot(date, budget) else { return false };
        job.date = Some(date);
        job.renew = true;
        self.pending.insert(pos, job);
        self.pending.truncate(room);
        true
    }

    /// Next candidate still admitted (the newest). Candidates overtaken in the
    /// meantime are discarded: `dropped` counts how many.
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

    /// A page with date `date` was stored: if the site was full, the oldest one
    /// leaves (as the writer thread will do).
    fn stored(&mut self, date: i64, cap: usize) {
        self.dates.push(Reverse(date));
        if self.archived >= cap {
            self.dates.pop();
        } else {
            self.archived += 1;
        }
    }
}

/// Renewal settings, if enabled: (minimum gap in seconds, attempts per site).
fn settings() -> Option<(i64, usize)> {
    let c = &crate::config::current().crawl;
    (c.prefer_recent && c.renew_full_sites && c.renew_per_host > 0).then(|| (c.renew_min_gap_days as i64 * 86_400, c.renew_per_host))
}

impl Crawler {
    /// Does the site already have all the pages it is allowed?
    pub(crate) fn host_full(&self, host: &str) -> bool {
        self.hosts.get(host).is_some_and(|h| h.taken >= self.cfg.max_per_host)
    }

    /// The site's renewal state, read from the store the first time.
    fn renewal(&mut self, host: &str) -> &mut Renewal {
        if !self.renewals.contains_key(host) {
            let pages = match &self.archive {
                Some(conn) => archived(conn, host).unwrap_or_else(|e| {
                    tracing::warn!("renewal of {host}: store not read: {e}");
                    vec![]
                }),
                None => vec![],
            };
            self.renewals.insert(host.to_string(), Renewal::from_pages(&pages));
        }
        self.renewals.get_mut(host).unwrap()
    }

    /// Can a page with this date enter the full site `host`?
    pub(crate) fn renew_admits(&mut self, host: &str, date: Option<i64>) -> bool {
        let Some((gap, _)) = settings() else { return false };
        if date.is_none() {
            return false;
        }
        admits(date, self.renewal(host).oldest(), gap)
    }

    /// Would an address with this date get among the candidates of the full site
    /// `host`? Used to avoid registering addresses that would be discarded at once.
    pub(crate) fn renew_wanted(&mut self, host: &str, date: Option<i64>) -> bool {
        let Some((_, budget)) = settings() else { return false };
        match date {
            Some(d) if self.renew_admits(host, date) => self.renewal(host).slot(d, budget).is_some(),
            _ => false,
        }
    }

    /// Offers a page for a full site: it joins the candidates if its date is
    /// admitted and it is among the newest the site can still attempt.
    pub(crate) fn offer_renewal(&mut self, job: Job, host: &str) {
        let Some((_, budget)) = settings() else { return };
        let date = job.hint_date();
        if !self.renew_admits(host, date) {
            return;
        }
        let r = self.renewal(host);
        let before = r.pending.len();
        // Beyond the number of attempts, the least recent candidate leaves.
        if !r.offer(job, date.unwrap_or_default(), budget) {
            return;
        }
        let after = r.pending.len();
        self.queued = self.queued + after - before;
        self.schedule(host);
    }

    /// The site filled up: its queue is emptied and every address goes through
    /// renewal (without renewal, or if not recent enough, it is discarded as before).
    pub(crate) fn renew_queue(&mut self, host: &str) {
        let Some(h) = self.hosts.get_mut(host) else { return };
        let jobs = std::mem::take(&mut h.queue);
        self.queued -= jobs.len();
        for job in jobs {
            self.offer_renewal(job, host);
        }
    }

    /// Next replacement to attempt for the site, if any.
    pub(crate) fn next_renewal(&mut self, host: &str) -> Option<Job> {
        let gap = settings().map_or(0, |s| s.0);
        let r = self.renewals.get_mut(host)?;
        let mut dropped = 0;
        let job = r.next(gap, &mut dropped);
        self.queued -= dropped + usize::from(job.is_some());
        job
    }

    /// Replacement `id` of site `host` was stored with date `date`: the writer
    /// thread removes the site's oldest dated page.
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
    fn admission_rule() {
        let y2014 = 1_406_678_400; // 30 July 2014
        assert!(admits(Some(y2014 + 40 * DAY), Some(y2014), 30 * DAY));
        assert!(!admits(Some(y2014 + 10 * DAY), Some(y2014), 30 * DAY), "too close to the oldest");
        assert!(!admits(Some(y2014), Some(y2014), 0), "same date: not newer");
        assert!(admits(Some(y2014 + 1), Some(y2014), 0));
        assert!(!admits(None, Some(y2014), 0), "no date, no entry");
        assert!(!admits(Some(y2014), None, 0), "site without dated pages: nothing to replace");
    }

    #[test]
    fn choosing_the_page_to_remove() {
        // Pages without a date are left alone; on equal dates the lowest id leaves.
        let pages = [(1, None), (2, Some(500)), (3, Some(100)), (4, Some(100)), (5, None)];
        assert_eq!(victim(&pages), Some((3, 100)));
        assert_eq!(victim(&[(1, None), (2, None)]), None);
        assert_eq!(page_date(0, "https://a.it/cronaca/2014/07/30/news/x"), super::super::recent::url_date(&Url::parse("https://a.it/2014/07/30/").unwrap()));
        assert_eq!(page_date(42, "https://a.it/2014/07/30/x"), Some(42));
        assert_eq!(page_date(0, "https://a.it/chi-siamo"), None);
    }

    #[test]
    fn newest_candidates_within_attempts() {
        let mut r = Renewal::from_pages(&[(1, Some(100)), (2, Some(200)), (3, None)]);
        assert_eq!(r.oldest(), Some(100));
        let job = |id: i64| Job::new(id, Url::parse(&format!("https://a.it/{id}")).unwrap(), 1);
        assert!(r.offer(job(10), 300, 2));
        assert!(r.offer(job(11), 500, 2));
        assert!(!r.offer(job(12), 250, 2), "older than the two already pending");
        assert!(r.offer(job(13), 400, 2));
        assert_eq!(r.pending.iter().map(|j| j.id).collect::<Vec<_>>(), vec![11, 13]);
        let mut dropped = 0;
        let first = r.next(0, &mut dropped).unwrap();
        assert_eq!((first.id, first.renew, dropped), (11, true, 0));
        // Once the first is stored, the oldest (100) leaves: now the oldest is 200.
        r.stored(500, 3);
        assert_eq!(r.oldest(), Some(200));
        // With a minimum gap of 250 the candidate dated 400 is no longer enough.
        assert!(r.next(250, &mut dropped).is_none());
        assert_eq!(dropped, 1);
        // Only one attempt left: of the two candidates the newest remains.
        assert!(r.offer(job(14), 900, 2) && r.offer(job(15), 950, 2));
        assert_eq!(r.pending.iter().map(|j| j.id).collect::<Vec<_>>(), vec![15]);
    }

    fn archive() -> (std::path::PathBuf, Connection) {
        let dir = std::env::temp_dir().join(format!("scandaglio-rinnovo-{}-{:?}", std::process::id(), std::thread::current().id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("crawl.db");
        let _ = std::fs::remove_file(&path);
        let c = crate::store::open(&path).unwrap();
        // Three pages of a.it: two articles from 2014 (one with a publication date) and the home page.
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
    fn removing_the_oldest_from_the_store() {
        let (_, mut c) = archive();
        let pages = archived(&c, "a.it").unwrap();
        assert_eq!(pages.len(), 3);
        assert_eq!(victim(&pages).map(|v| v.0), Some(3), "the 2014-05 publication is older than 30 July");
        // A new article arrives: with the limit at 3 the oldest dated article leaves.
        c.execute_batch(
            "INSERT INTO urls(id, url, host, depth, status) VALUES (5, 'https://a.it/nuovo', 'a.it', 1, 1);
             INSERT INTO pages(url_id, final_url, title, description, headings, body, lang, simhash, http_status, fetched_at)
             VALUES (5, 'https://a.it/nuovo', 't', '', '', 'x', 'it', 0, 200, 0);",
        )
        .unwrap();
        let tx = c.transaction().unwrap();
        assert_eq!(evict(&tx, 5, "a.it", 1_790_000_000, 3).unwrap(), Some(3));
        // Below the limit nothing leaves; the home page (no date) always stays.
        assert_eq!(evict(&tx, 5, "a.it", 1_790_000_000, 3).unwrap(), None);
        let left: Vec<i64> = tx.prepare("SELECT url_id FROM pages p JOIN urls u ON u.id = p.url_id WHERE u.host = 'a.it' ORDER BY url_id").unwrap()
            .query_map([], |r| r.get(0)).unwrap().collect::<Result<_, _>>().unwrap();
        assert_eq!(left, vec![1, 2, 5]);
        let (status, reason): (i64, String) = tx
            .query_row("SELECT u.status, r.reason FROM urls u JOIN removed r ON r.url = u.url WHERE u.id = 3", [], |r| Ok((r.get(0)?, r.get(1)?)))
            .unwrap();
        assert_eq!((status, reason.as_str()), (crate::store::ST_GONE, REPLACED));
        // If the new one is the oldest of all, it is the one that leaves.
        assert_eq!(evict(&tx, 5, "a.it", 1_000_000_000, 2).unwrap(), Some(5));
    }

    #[test]
    fn full_site_accepts_only_newer_pages() {
        let (path, _c) = archive();
        let (mut c, _rx) = super::super::setup::test_crawler(&path, 3);
        assert!(c.host_full("a.it"));
        let u = |s: &str| Url::parse(s).unwrap();
        // Older than the oldest (May 2014): discarded.
        assert!(c.add_link(u("https://a.it/2013/01/01/vecchia"), 1, None).is_none());
        // No date: discarded (unknown whether it is newer).
        assert!(c.add_link(u("https://a.it/senza-data"), 1, None).is_none());
        // Newer: it joins the candidates and the site is queued again.
        assert!(c.add_link(u("https://a.it/2026/12/01/nuova"), 1, None).is_some());
        assert!(c.renewals["a.it"].has_pending());
        assert_eq!(c.queued, 1);
        let job = c.next_renewal("a.it").unwrap();
        assert!(job.renew && job.url.path().contains("2026"));
        assert_eq!(c.queued, 0);
        // A site that is not full does not go through renewal.
        assert!(!c.host_full("b.it"));
    }
}
