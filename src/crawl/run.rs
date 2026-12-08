// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Main crawler loop: resume, suggested sites, dispatching requests, logging.

use super::fetch::{build_client, fetch_page, fetch_robots_raw, RobotsFetch};
use super::host::RobotsState;
use super::{registry, setup, CrawlConfig, Crawler, Outcome};
use crate::store::{self, DbMsg};
use anyhow::{Context, Result};
use std::collections::HashMap;
use tokio::sync::mpsc;
use tokio::time::{Duration, Instant};
use tracing::info;

pub async fn run(mut cfg: CrawlConfig) -> Result<()> {
    std::fs::create_dir_all(&cfg.data)?;
    let db_path = cfg.data.join("crawl.db");
    let conn = store::open(&db_path).context("opening the store")?;
    let (rows, stored) = store::load_state(&conn)?;
    let lang_stats = store::load_lang_stats(&conn)?;
    drop(conn);
    let (db, writer) = store::spawn_writer(db_path.clone())?;
    let client = build_client()?;

    // Suggestions approved in the admin panel, in addition to those in the configuration.
    let mut approved = if cfg.refresh.is_none() { registry::approved_suggestions(&cfg.data) } else { vec![] };
    let (stale, feed_urls) = match &cfg.refresh {
        Some(r) => {
            let conn = store::open(&db_path)?;
            (super::refresh::load_stale(&conn, r.older_than_days, r.max_pages)?, super::feeds::load(&conn, r.max_feeds)?)
        }
        None => (vec![], vec![]),
    };
    cfg.suggest.extend(approved.iter().cloned());
    let run_id = registry::start_run(&db_path, stored)?;
    let archive = store::open(&db_path).ok();
    let mut c = setup::prepare(cfg, db, rows, stored, lang_stats, archive);
    if c.cfg.refresh.is_some() {
        let n = c.add_refresh_jobs(stale);
        info!("refresh: {n} pages to recheck");
        let feeds = super::feeds::read_all(&client, feed_urls).await;
        let mut fresh = 0;
        for (feed, items) in feeds {
            for (u, date) in items {
                if !c.seen.contains_key(u.as_str()) && c.add_link_dated(u, 1, None, date).is_some() {
                    fresh += 1;
                }
            }
            let _ = c.db.send(DbMsg::FeedChecked { url: feed });
        }
        info!("feeds: {fresh} new pages found");
    }


    let (otx, mut orx) = mpsc::unbounded_channel::<Outcome>();
    let mut inflight = 0usize;
    let mut inflight_pages = 0usize;
    let mut stopping = false;
    let ctrlc = tokio::signal::ctrl_c();
    tokio::pin!(ctrlc);
    let started = Instant::now();
    let start_stored = c.stored;
    // Requests for robots.txt and sitemaps: at most half of the slots, so that
    // pages keep coming while the crawler gets to know many sites (after a restart).
    let robots_cap = (c.cfg.concurrency / 2).max(1);
    let mut robots_inflight = 0usize;
    // New pages per run (crawl.max_pages_per_run; not for refresh): then the crawl ends.
    let per_run = if c.cfg.refresh.is_none() { crate::config::current().crawl.max_pages_per_run } else { 0 };
    let mut per_run_logged = false;
    let mut last_log = Instant::now();
    let mut last_suggest = Instant::now();

    loop {
        if !stopping {
            let now = Instant::now();
            // First the sites waiting for their robots.txt, as slots free up.
            while inflight < c.cfg.concurrency && robots_inflight < robots_cap {
                let Some(host) = c.robots_wait.pop_front() else { break };
                if let Start::Task = start_robots(&mut c, &host, &client, &otx, true) {
                    inflight += 1;
                    robots_inflight += 1;
                }
            }
            let run_full = per_run > 0 && c.stored + inflight_pages >= start_stored + per_run;
            if run_full && !per_run_logged {
                per_run_logged = true;
                info!("{per_run} new pages in this crawl (crawl.max_pages_per_run): finishing after the suggested sites");
            }
            while inflight < c.cfg.concurrency {
                let limit_reached = c.stored + inflight_pages >= c.cfg.max_pages || run_full;
                let Some(host) = c.pick(now, limit_reached) else { break };
                let max_per_host = c.cfg.max_per_host;
                let h = c.hosts.get_mut(&host).unwrap();
                h.scheduled = false;
                if h.busy || h.dead {
                    continue;
                }
                match &h.robots {
                    RobotsState::Fetching => continue,
                    RobotsState::Unknown => {
                        let network = robots_inflight < robots_cap;
                        match start_robots(&mut c, &host, &client, &otx, network) {
                            Start::Task => {
                                inflight += 1;
                                robots_inflight += 1;
                            }
                            // Slots for robots.txt all taken: the site waits its turn.
                            Start::Wait => c.robots_wait.push_back(host),
                            Start::Resolved | Start::Skip => {}
                        }
                    }
                    RobotsState::Ready(robot) => {
                        let robot = robot.clone();
                        let Some(job) = c.take_job(&host, robot.as_deref()) else { continue };
                        let h = c.hosts.get_mut(&host).unwrap();
                        h.busy = true;
                        // Replacements in full sites do not count toward the per-site limit.
                        if !job.renew {
                            h.taken += 1;
                            if h.taken >= max_per_host {
                                // Full site: only possible replacements remain in its queue.
                                c.renew_queue(&host);
                            }
                        }
                        inflight += 1;
                        inflight_pages += 1;
                        let (client, otx, host) = (client.clone(), otx.clone(), host.clone());
                        tokio::spawn(async move {
                            let result = fetch_page(client, job.url.clone(), job.refresh).await;
                            let _ = otx.send(Outcome::Page { host, job, result });
                        });
                    }
                }
            }
        }

        let run_done = per_run > 0 && c.stored >= start_stored + per_run;
        let done = ((c.stored >= c.cfg.max_pages || run_done) && c.suggested.is_empty())
            || (c.heaps_empty() && c.robots_wait.is_empty())
            || stopping;
        if inflight == 0 && done {
            break;
        }

        let wake = c
            .next_ready_at()
            .unwrap_or_else(|| Instant::now() + Duration::from_secs(1))
            .clamp(Instant::now() + Duration::from_millis(20), Instant::now() + Duration::from_secs(1));
        tokio::select! {
            Some(o) = orx.recv() => {
                inflight -= 1;
                match o {
                    Outcome::Page { .. } => inflight_pages -= 1,
                    Outcome::Robots { .. } => robots_inflight = robots_inflight.saturating_sub(1),
                }
                c.handle(o);
            }
            _ = tokio::time::sleep_until(wake) => {}
            _ = &mut ctrlc, if !stopping => {
                stopping = true;
                info!("stop requested: waiting for the {inflight} requests in flight");
            }
        }

        if last_log.elapsed() >= Duration::from_secs(10) {
            last_log = Instant::now();
            let secs = started.elapsed().as_secs_f64().max(1.0);
            info!(
                "pages {}/{} · {:.1} pages/s · in flight {} · queued {} · hosts {} · errors {}",
                c.stored,
                c.cfg.max_pages,
                (c.stored - start_stored) as f64 / secs,
                inflight,
                c.queued,
                c.hosts.len(),
                c.errors
            );
            info!("languages: {}", lang_shares(&c.stored_by_lang, c.stored));
            registry::progress(&c.db, run_id, c.stored, c.errors, false, stopping);
        }
        // Every minute: suggestions approved meanwhile in the admin panel go
        // straight to the head of the queue; those already stored are marked as indexed.
        if c.cfg.refresh.is_none() && !stopping && last_suggest.elapsed() >= Duration::from_secs(60) {
            last_suggest = Instant::now();
            let data = c.cfg.data.clone();
            for s in registry::approved_suggestions(&data) {
                if approved.contains(&s) {
                    continue;
                }
                if let Some(u) = crate::urlnorm::parse_abs(&s) {
                    info!("new approved suggestion: {s}");
                    c.push_suggested(u, None);
                }
                approved.push(s);
            }
            registry::mark_indexed(&data, &approved);
        }
    }

    info!("languages: {}", lang_shares(&c.stored_by_lang, c.stored));
    registry::progress(&c.db, run_id, c.stored, c.errors, true, stopping);
    let data = c.cfg.data.clone();
    let Crawler { db, stored, hosts, errors, .. } = c;
    drop(db);
    writer.join().map_err(|_| anyhow::anyhow!("writer thread ended abnormally"))??;
    registry::mark_indexed(&data, &approved);
    info!(
        "done: {stored} pages stored, {} hosts seen, {errors} errors, {:.0} s",
        hosts.len(),
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

/// What `start_robots` did with a site whose robots.txt is not known yet.
enum Start {
    /// A request went out (robots.txt and/or sitemaps).
    Task,
    /// Known from the store: the site is ready without any request.
    Resolved,
    /// A request is needed but no slot is free.
    Wait,
    /// Nothing to do (site busy, closed or without a queue).
    Skip,
}

/// robots.txt of a site kept in the store: (kind, text, read at, sitemaps read at).
fn cached_robots(c: &Crawler, host: &str) -> Option<(i64, Option<Vec<u8>>, i64, i64)> {
    let conn = c.archive.as_ref()?;
    conn.prepare_cached("SELECT kind, body, fetched_at, sitemaps_at FROM robots WHERE host = ?1")
        .ok()?
        .query_row([host], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))
        .ok()
}

/// Gets the robots.txt of `host` ready: from the store if read recently
/// (crawl.robots_cache_hours; sitemaps every crawl.sitemap_every_days),
/// otherwise with a request, if `network` allows one.
fn start_robots(c: &mut Crawler, host: &str, client: &reqwest::Client, otx: &mpsc::UnboundedSender<Outcome>, network: bool) -> Start {
    let Some(h) = c.hosts.get(host) else { return Start::Skip };
    if h.busy || h.dead || !matches!(h.robots, RobotsState::Unknown) {
        return Start::Skip;
    }
    let Some(url) = h.queue.front().map(|j| j.url.clone()).or_else(|| c.renewals.get(host).and_then(|r| r.first_url())) else {
        return Start::Skip;
    };
    let origin = url.origin().ascii_serialization();
    let cfg = crate::config::current();
    // Feeds read right away only for suggested sites, not during refresh.
    let feeds = h.suggested && c.cfg.refresh.is_none() && cfg.crawl.suggested_feeds;
    let now = chrono::Utc::now().timestamp();
    let (robot_hours, sitemap_days) = (cfg.crawl.robots_cache_hours as i64, cfg.crawl.sitemap_every_days as i64);
    let cached = cached_robots(c, host).filter(|(_, _, at, _)| robot_hours > 0 && now - at < robot_hours * 3600);
    let mut sitemaps_due = true;
    if let Some((kind, body, _, sitemaps_at)) = &cached {
        let fetch = RobotsFetch { kind: Some(*kind), body: body.clone() };
        let robot = fetch.robot();
        let declared = robot.as_ref().is_some_and(|r| !r.sitemaps.is_empty());
        sitemaps_due = declared && (sitemap_days == 0 || now - sitemaps_at >= sitemap_days * 86400);
        if !sitemaps_due && !feeds {
            // Everything known: the site is ready without any request.
            let h = c.hosts.get_mut(host).unwrap();
            h.robots = RobotsState::Fetching;
            h.busy = true;
            c.handle(Outcome::Robots { host: host.to_string(), robot, reachable: fetch.reachable(), retry: false, sitemap: vec![], feeds: vec![] });
            return Start::Resolved;
        }
    }
    if !network {
        return Start::Wait;
    }
    let h = c.hosts.get_mut(host).unwrap();
    h.robots = RobotsState::Fetching;
    h.busy = true;
    let (client, otx, host, db) = (client.clone(), otx.clone(), host.to_string(), c.db.clone());
    let delay = c.cfg.delay;
    let cached = cached.map(|(kind, body, _, _)| RobotsFetch { kind: Some(kind), body });
    tokio::spawn(async move {
        let from_store = cached.is_some();
        let fetch = match cached {
            Some(f) => f,
            None => fetch_robots_raw(&client, &origin).await,
        };
        let robot = fetch.robot();
        let reachable = fetch.reachable();
        // The declared sitemaps: pages to discover without following every link.
        let declared = robot.as_ref().map(|r| r.sitemaps.clone()).unwrap_or_default();
        let read_sitemaps = reachable && sitemaps_due && !declared.is_empty();
        let sitemap = if read_sitemaps { super::sitemap::discover(&client, &declared, &host, delay).await } else { vec![] };
        let feeds = if reachable && feeds { super::feeds::discover(&client, robot.as_ref(), &origin, &host, delay).await } else { vec![] };
        // Kept in the store only when the site answered: errors are retried, not remembered.
        if reachable {
            let robots = (!from_store).then(|| (fetch.kind.unwrap_or(super::fetch::ROBOTS_NONE), fetch.body.clone()));
            let _ = db.send(DbMsg::Robots { host: host.clone(), robots, sitemaps: read_sitemaps });
        }
        let _ = otx.send(Outcome::Robots { host, robot, reachable, retry: !reachable, sitemap, feeds });
    });
    Start::Task
}

/// "en 35% · de 9% · it 8% …" for the log.
pub(crate) fn lang_shares(by_lang: &HashMap<String, usize>, total: usize) -> String {
    let mut v: Vec<(&String, &usize)> = by_lang.iter().collect();
    v.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    v.iter()
        .take(8)
        .map(|(l, n)| format!("{l} {:.0}%", **n as f64 * 100.0 / total.max(1) as f64))
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crawl::setup::test_crawler;
    use url::Url;

    fn crawler(name: &str) -> (Crawler, std::sync::mpsc::Receiver<DbMsg>, rusqlite::Connection) {
        let dir = std::env::temp_dir().join(format!("scandaglio-robots-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("crawl.db");
        let _ = std::fs::remove_file(&path);
        let (c, rx) = test_crawler(&path, 10);
        (c, rx, crate::store::open(&path).unwrap())
    }

    fn remember(conn: &rusqlite::Connection, host: &str, body: &str, age_hours: i64, sitemaps_age_days: i64) {
        let now = chrono::Utc::now().timestamp();
        conn.execute(
            "INSERT INTO robots(host, fetched_at, kind, body, sitemaps_at) VALUES (?1, ?2, 0, ?3, ?4)",
            rusqlite::params![host, now - age_hours * 3600, body.as_bytes(), now - sitemaps_age_days * 86400],
        )
        .unwrap();
    }

    #[test]
    fn robots_from_the_store_without_requests() {
        let (mut c, _rx, conn) = crawler("cache");
        let (client, (otx, _orx)) = (reqwest::Client::new(), mpsc::unbounded_channel());
        let u = |s: &str| Url::parse(s).unwrap();
        // Read an hour ago, no sitemaps: ready at once, with its rules.
        remember(&conn, "a.it", "User-agent: *\nDisallow: /private\n", 1, 0);
        c.add_link(u("https://a.it/page"), 1, None);
        assert!(matches!(start_robots(&mut c, "a.it", &client, &otx, false), Start::Resolved));
        let h = &c.hosts["a.it"];
        assert!(!h.busy && matches!(h.robots, RobotsState::Ready(Some(_))));
        // Read two days ago: too old, a request is needed (none allowed here).
        remember(&conn, "b.it", "User-agent: *\nDisallow:\n", 48, 0);
        c.add_link(u("https://b.it/page"), 1, None);
        assert!(matches!(start_robots(&mut c, "b.it", &client, &otx, false), Start::Wait));
        // Fresh robots.txt but sitemaps read 10 days ago: the sitemaps are due.
        remember(&conn, "c.it", "User-agent: *\nSitemap: https://c.it/sitemap.xml\n", 1, 10);
        c.add_link(u("https://c.it/page"), 1, None);
        assert!(matches!(start_robots(&mut c, "c.it", &client, &otx, false), Start::Wait));
        // Never seen: a request is needed.
        c.add_link(u("https://d.it/page"), 1, None);
        assert!(matches!(start_robots(&mut c, "d.it", &client, &otx, false), Start::Wait));
    }

    #[test]
    fn unreachable_site_is_retried_before_being_set_aside() {
        let (mut c, _rx, _conn) = crawler("retry");
        let u = |s: &str| Url::parse(s).unwrap();
        c.add_link(u("https://down.it/a"), 1, None);
        c.add_link(u("https://down.it/b"), 1, None);
        let fail = |c: &mut Crawler| {
            c.host_mut("down.it").busy = true;
            c.handle(Outcome::Robots { host: "down.it".into(), robot: None, reachable: false, retry: true, sitemap: vec![], feeds: vec![] });
        };
        let retries = crate::config::current().crawl.unreachable_retries;
        for n in 1..=retries {
            fail(&mut c);
            let h = &c.hosts["down.it"];
            assert!(!h.dead && !h.busy && h.queue.len() == 2 && h.robot_tries == n, "attempt {n}");
            assert!(matches!(h.robots, RobotsState::Unknown));
            assert!(h.next_at > Instant::now() + Duration::from_secs(500));
        }
        fail(&mut c);
        let h = &c.hosts["down.it"];
        assert!(h.dead && h.queue.is_empty(), "set aside after {retries} retries");
    }
}
