// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! What to do with a fetched page: duplicates, canonicals, links, storage.

use super::host::RobotsState;
use super::{reasons, Crawler, Fetched, Job, Outcome};
use crate::store::{DbMsg, PageRec, ST_DUPLICATE, ST_SKIPPED, ST_STORED};
use crate::text;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::time::Duration;
use tracing::debug;

impl Crawler {
    pub(crate) fn handle(&mut self, o: Outcome) {
        match o {
            Outcome::Robots { host, robot, reachable, retry, sitemap, feeds } => {
                // A site that did not answer is tried again later (crawl.unreachable_retries),
                // after 10, 20… minutes, before setting its pages aside for this crawl.
                if !reachable && retry {
                    let retries = crate::config::current().crawl.unreachable_retries;
                    let h = self.host_mut(&host);
                    if h.robot_tries < retries {
                        h.robot_tries += 1;
                        h.robots = RobotsState::Unknown;
                        h.busy = false;
                        h.next_at = tokio::time::Instant::now() + Duration::from_secs(600 * u64::from(h.robot_tries));
                        debug!("{host}: no answer, retry {} of {retries}", h.robot_tries);
                        self.schedule(&host);
                        return;
                    }
                }
                let min_delay = self.cfg.delay;
                let mut dropped = 0;
                let mut dropped_ids = Vec::new();
                {
                    let h = self.host_mut(&host);
                    if !reachable {
                        h.dead = true;
                        dropped = h.queue.len();
                        dropped_ids = h.queue.iter().map(|j| j.id).collect();
                        h.queue.clear();
                    } else {
                        if let Some(d) = robot.as_ref().and_then(|r| r.delay) {
                            h.delay = min_delay.max(Duration::from_secs_f32(d.clamp(0.0, crate::config::current().crawl.max_crawl_delay_secs as f32)));
                        }
                        h.robots = RobotsState::Ready(robot.map(Arc::new));
                    }
                }
                if !reachable {
                    self.queued -= dropped + self.renewals.get_mut(&host).map_or(0, |r| r.clear());
                    debug!("host unreachable: {host}");
                    // They stay queued for the next crawl; only the reason is recorded.
                    for id in dropped_ids {
                        self.why(id, reasons::UNREACHABLE);
                    }
                }
                self.refresh_host(&host, reachable);
                let found = sitemap.len();
                let depth = self.cfg.max_depth.min(1);
                for (u, date) in sitemap {
                    self.add_link_dated(u, depth, None, date);
                }
                if found > 0 {
                    debug!("{host}: {found} pages from the sitemaps");
                }
                // Feed entries after the sitemaps, so they jump ahead of everything
                // (except the suggested page). The feeds are kept for refreshes.
                for (feed, items) in feeds {
                    let n = self.add_first(&host, items, depth);
                    debug!("{host}: {n} pages from feed {feed}");
                    let _ = self.db.send(DbMsg::Feed { url: feed.to_string(), host: host.clone() });
                }
                self.finish_host(&host);
            }
            Outcome::Page { host, job, result } => {
                self.handle_page(&host, job, result);
                self.finish_host(&host);
            }
        }
    }

    pub(crate) fn handle_page(&mut self, host: &str, job: Job, result: Result<Fetched, String>) {
        self.frontier = self.frontier.saturating_sub(1);
        if job.refresh.is_some() && self.refresh_outcome(&job, &result) {
            return;
        }
        let f = match result {
            Ok(f) => f,
            Err(e) => {
                self.errors += 1;
                debug!("error {}: {e}", job.url);
                self.why(job.id, reasons::network(&e));
                let _ = self.db.send(DbMsg::Done { id: job.id, status: ST_SKIPPED, page: None, links: vec![] });
                return;
            }
        };
        let skip = |s: &mut Self| {
            let _ = s.db.send(DbMsg::Done { id: job.id, status: ST_SKIPPED, page: None, links: vec![] });
        };
        let Some(p) = f.parsed else {
            self.why(job.id, if f.status != 200 { reasons::http(f.status) } else { reasons::NOT_HTML.to_string() });
            return skip(self);
        };

        // Same page reached another way (redirect).
        if !self.fetched_final.insert(f.final_url.as_str().to_string()) {
            self.why(job.id, reasons::DUPLICATE);
            let _ = self.db.send(DbMsg::Done { id: job.id, status: ST_DUPLICATE, page: None, links: vec![] });
            return;
        }

        // Automatic redirect (meta refresh): fetch the target, not this page.
        if let Some(r) = &p.refresh {
            if r != &f.final_url && !self.fetched_final.contains(r.as_str()) {
                self.add_url(r.clone(), job.depth, true, Some(&p.lang));
                self.why(job.id, reasons::REFRESH);
                let _ = self.db.send(DbMsg::Done { id: job.id, status: ST_DUPLICATE, page: None, links: vec![] });
                return;
            }
        }
        for feed in &p.feeds {
            let _ = self.db.send(DbMsg::Feed { url: feed.as_str().to_string(), host: crate::urlnorm::host_key(feed) });
        }

        // The declared canonical URL is a different one, on the same host: fetch that one.
        if let Some(c) = &p.canonical {
            if c != &f.final_url
                && c != &job.url
                && c.host_str() == f.final_url.host_str()
                && !self.fetched_final.contains(c.as_str())
                && !self.seen.contains_key(c.as_str())
            {
                self.add_url(c.clone(), job.depth, true, Some(&p.lang));
                self.why(job.id, reasons::CANONICAL);
                let _ = self.db.send(DbMsg::Done { id: job.id, status: ST_DUPLICATE, page: None, links: vec![] });
                return;
            }
        }

        // The suggested site redirects to another name of the same site (acca.it →
        // www.acca.it): mark that one as suggested too, or with a full queue
        // (crawl.max_frontier) its links would be left out and it would stop at the first page.
        let final_host = crate::urlnorm::host_key(&f.final_url);
        if final_host != host && self.hosts.get(host).is_some_and(|h| h.suggested) && same_site(host, &final_host) {
            self.host_mut(&final_host).suggested = true;
        }

        let mut links: HashMap<i64, String> = HashMap::new();
        if !p.nofollow {
            let follow = job.depth < self.cfg.max_depth && self.cfg.refresh.is_none();
            for l in p.links {
                if l.nofollow {
                    continue;
                }
                let id = if follow {
                    let Some(id) = self.add_link(l.url, job.depth + 1, Some(&p.lang)) else { continue };
                    id
                } else if let Some(&id) = self.seen.get(l.url.as_str()) {
                    id
                } else {
                    continue;
                };
                if id != job.id {
                    let e = links.entry(id).or_default();
                    if e.is_empty() {
                        *e = l.anchor;
                    }
                }
            }
        }
        let links: Vec<(i64, String)> = links.into_iter().collect();

        let indexable = !p.noindex && p.body.chars().count() >= crate::config::current().crawl.min_text_chars;
        let suggested = self.hosts.get(host).is_some_and(|h| h.suggested);
        let refetch = self.refetch.remove(&job.id);
        // During refresh, new pages (from feeds) always respect the limit.
        let room = self.stored < self.cfg.max_pages || (suggested && self.cfg.refresh.is_none());
        // Replacement in a full site: the publication date found in the page
        // counts, if any, otherwise the one it was admitted with. It takes the
        // place of an older page, so it does not grow the store.
        let renew = job.renew.then(|| p.published.or(job.date));
        let fits = match renew {
            Some(date) => indexable && self.renew_admits(host, date),
            None => refetch || room,
        };
        if indexable && fits {
            if !refetch && renew.is_none() {
                self.stored += 1;
            }
            if !p.lang.is_empty() && !refetch && renew.is_none() {
                *self.stored_by_lang.entry(p.lang.clone()).or_default() += 1;
                *self.host_mut(host).lang_counts.entry(p.lang.clone()).or_default() += 1;
            }
            let (trackers, tracker_hosts) = match &self.trackers {
                Some(list) => {
                    let found = crate::trackers::found(&f.final_url, &p.resources, list);
                    (found.len() as i64, found.join(" "))
                }
                None => (crate::trackers::UNKNOWN, String::new()),
            };
            let rec = PageRec {
                final_url: f.final_url.as_str().to_string(),
                simhash: text::simhash(&p.body),
                title: p.title,
                description: p.description,
                headings: p.headings,
                body: p.body,
                lang: p.lang,
                http_status: f.status,
                published: p.published,
                rich: if p.rich.is_empty() { String::new() } else { serde_json::to_string(&p.rich).unwrap_or_default() },
                images: if p.images.is_empty() { String::new() } else { serde_json::to_string(&p.images).unwrap_or_default() },
                og_image: p.og_image.as_ref().map(|u| u.to_string()).unwrap_or_default(),
                filetype: p.filetype.clone().unwrap_or_else(|| "html".into()),
                trackers,
                tracker_hosts,
            };
            let _ = self.db.send(DbMsg::Done { id: job.id, status: ST_STORED, page: Some(rec), links });
            if let Some(Some(date)) = renew {
                self.renewed(host, job.id, date);
            }
        } else {
            self.why(job.id, if p.noindex { reasons::NOINDEX } else if !indexable { reasons::SHORT } else { reasons::LIMIT });
            let _ = self.db.send(DbMsg::Done { id: job.id, status: ST_SKIPPED, page: None, links });
        }
    }
}

/// Two names of the same site: equal without "www.", or one a subdomain of the other.
fn same_site(a: &str, b: &str) -> bool {
    let (a, b) = (a.strip_prefix("www.").unwrap_or(a), b.strip_prefix("www.").unwrap_or(b));
    a == b || a.ends_with(&format!(".{b}")) || b.ends_with(&format!(".{a}"))
}

#[cfg(test)]
mod tests {
    #[test]
    fn same_site_names() {
        assert!(super::same_site("acca.it", "www.acca.it"));
        assert!(super::same_site("www.esempio.it", "blog.esempio.it"));
        assert!(!super::same_site("acca.it", "accasoftware.com"));
        assert!(!super::same_site("ca.it", "acca.it"));
    }
}
