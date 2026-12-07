// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Main crawler loop: resume, suggested sites, dispatching requests, logging.

use super::fetch::{build_client, fetch_page, fetch_robots};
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
    let mut last_log = Instant::now();
    let mut last_suggest = Instant::now();

    loop {
        if !stopping {
            let now = Instant::now();
            while inflight < c.cfg.concurrency {
                let limit_reached = c.stored + inflight_pages >= c.cfg.max_pages;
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
                        let Some(url) = h.queue.front().map(|j| j.url.clone()).or_else(|| c.renewals.get(&host).and_then(|r| r.first_url())) else {
                            continue;
                        };
                        let origin = url.origin().ascii_serialization();
                        // Feeds read right away only for suggested sites, not during refresh.
                        let feeds = h.suggested && c.cfg.refresh.is_none() && crate::config::current().crawl.suggested_feeds;
                        h.robots = RobotsState::Fetching;
                        h.busy = true;
                        inflight += 1;
                        let (client, otx, host) = (client.clone(), otx.clone(), host.clone());
                        let delay = c.cfg.delay;
                        tokio::spawn(async move {
                            let (robot, reachable) = fetch_robots(client.clone(), origin.clone()).await;
                            // The declared sitemaps: pages to discover without following every link.
                            let declared = robot.as_ref().map(|r| r.sitemaps.clone()).unwrap_or_default();
                            let sitemap = if reachable && !declared.is_empty() {
                                super::sitemap::discover(&client, &declared, &host, delay).await
                            } else {
                                vec![]
                            };
                            let feeds = if reachable && feeds {
                                super::feeds::discover(&client, robot.as_ref(), &origin, &host, delay).await
                            } else {
                                vec![]
                            };
                            let _ = otx.send(Outcome::Robots { host, robot, reachable, sitemap, feeds });
                        });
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

        let done = (c.stored >= c.cfg.max_pages && c.suggested.is_empty()) || c.heaps_empty() || stopping;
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
                if matches!(o, Outcome::Page { .. }) {
                    inflight_pages -= 1;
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
