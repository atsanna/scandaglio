//! Ciclo principale del crawler: ripresa, siti segnalati, invio delle richieste, registro.

use super::fetch::{build_client, fetch_page, fetch_robots};
use super::host::RobotsState;
use super::{registry, setup, CrawlConfig, Crawler, Outcome};
use crate::store::{self, DbMsg, ST_SKIPPED};
use anyhow::{Context, Result};
use std::collections::HashMap;
use tokio::sync::mpsc;
use tokio::time::{Duration, Instant};
use tracing::info;

pub async fn run(mut cfg: CrawlConfig) -> Result<()> {
    std::fs::create_dir_all(&cfg.data)?;
    let db_path = cfg.data.join("crawl.db");
    let conn = store::open(&db_path).context("apertura archivio")?;
    let (rows, stored) = store::load_state(&conn)?;
    let lang_stats = store::load_lang_stats(&conn)?;
    drop(conn);
    let (db, writer) = store::spawn_writer(db_path.clone())?;
    let client = build_client()?;

    // Segnalazioni approvate dall'amministrazione, oltre a quelle della configurazione.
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
    let mut c = setup::prepare(cfg, db, rows, stored, lang_stats);
    if c.cfg.refresh.is_some() {
        let n = c.add_refresh_jobs(stale);
        info!("aggiornamento: {n} pagine da ricontrollare");
        let feeds = super::feeds::read_all(&client, feed_urls).await;
        let mut fresh = 0;
        for (feed, items) in feeds {
            for u in items {
                if !c.seen.contains_key(u.as_str()) {
                    c.add_link(u, 1, None);
                    fresh += 1;
                }
            }
            let _ = c.db.send(DbMsg::FeedChecked { url: feed });
        }
        info!("feed: {fresh} pagine nuove trovate");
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
                        let Some(job) = h.queue.front() else { continue };
                        let origin = job.url.origin().ascii_serialization();
                        h.robots = RobotsState::Fetching;
                        h.busy = true;
                        inflight += 1;
                        let (client, otx, host) = (client.clone(), otx.clone(), host.clone());
                        let delay = c.cfg.delay;
                        tokio::spawn(async move {
                            let (robot, reachable) = fetch_robots(client.clone(), origin).await;
                            // Le sitemap dichiarate: pagine da scoprire senza seguire tutti i link.
                            let declared = robot.as_ref().map(|r| r.sitemaps.clone()).unwrap_or_default();
                            let sitemap = if reachable && !declared.is_empty() {
                                super::sitemap::discover(&client, &declared, &host, delay).await
                            } else {
                                vec![]
                            };
                            let _ = otx.send(Outcome::Robots { host, robot, reachable, sitemap });
                        });
                    }
                    RobotsState::Ready(robot) => {
                        let robot = robot.clone();
                        let mut picked = None;
                        while let Some(job) = h.queue.pop_front() {
                            c.queued -= 1;
                            let allowed = robot.as_ref().is_none_or(|r| r.allowed(job.url.as_str()));
                            if allowed {
                                picked = Some(job);
                                break;
                            }
                            if job.refresh.is_some() {
                                // Ricontrollo ora vietato da robots.txt: la pagina esce dall'indice.
                                c.refetch.remove(&job.id);
                                let _ = c.db.send(DbMsg::Gone { id: job.id, reason: "vietata da robots.txt".into() });
                            } else {
                                let _ = c.db.send(DbMsg::Reason { id: job.id, reason: super::reasons::ROBOTS.into() });
                                let _ = c.db.send(DbMsg::Done { id: job.id, status: ST_SKIPPED, page: None, links: vec![] });
                            }
                        }
                        let Some(job) = picked else { continue };
                        h.busy = true;
                        h.taken += 1;
                        if h.taken >= max_per_host {
                            let dropped = h.queue.len();
                            h.queue.clear();
                            c.queued -= dropped;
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
                info!("interruzione richiesta: attendo le {inflight} richieste in corso");
            }
        }

        if last_log.elapsed() >= Duration::from_secs(10) {
            last_log = Instant::now();
            let secs = started.elapsed().as_secs_f64().max(1.0);
            info!(
                "pagine {}/{} · {:.1} pagine/s · in corso {} · in coda {} · host {} · errori {}",
                c.stored,
                c.cfg.max_pages,
                (c.stored - start_stored) as f64 / secs,
                inflight,
                c.queued,
                c.hosts.len(),
                c.errors
            );
            info!("lingue: {}", lang_shares(&c.stored_by_lang, c.stored));
            registry::progress(&c.db, run_id, c.stored, c.errors, false, stopping);
        }
        // Ogni minuto: segnalazioni approvate nel frattempo dall'amministrazione,
        // subito in testa alla coda; quelle già archiviate passano a «indicizzata».
        if c.cfg.refresh.is_none() && !stopping && last_suggest.elapsed() >= Duration::from_secs(60) {
            last_suggest = Instant::now();
            let data = c.cfg.data.clone();
            for s in registry::approved_suggestions(&data) {
                if approved.contains(&s) {
                    continue;
                }
                if let Some(u) = crate::urlnorm::parse_abs(&s) {
                    info!("nuova segnalazione approvata: {s}");
                    c.push_suggested(u, None);
                }
                approved.push(s);
            }
            registry::mark_indexed(&data, &approved);
        }
    }

    info!("lingue: {}", lang_shares(&c.stored_by_lang, c.stored));
    registry::progress(&c.db, run_id, c.stored, c.errors, true, stopping);
    let data = c.cfg.data.clone();
    let Crawler { db, stored, hosts, errors, .. } = c;
    drop(db);
    writer.join().map_err(|_| anyhow::anyhow!("thread di scrittura terminato male"))??;
    registry::mark_indexed(&data, &approved);
    info!(
        "fine: {stored} pagine archiviate, {} host visti, {errors} errori, {:.0} s",
        hosts.len(),
        started.elapsed().as_secs_f64()
    );
    Ok(())
}

/// "en 35% · de 9% · it 8% …" per il registro.
pub(crate) fn lang_shares(by_lang: &HashMap<String, usize>, total: usize) -> String {
    let mut v: Vec<(&String, &usize)> = by_lang.iter().collect();
    v.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    v.iter()
        .take(8)
        .map(|(l, n)| format!("{l} {:.0}%", **n as f64 * 100.0 / total.max(1) as f64))
        .collect::<Vec<_>>()
        .join(" · ")
}
