//! Ciclo principale del crawler: ripresa, siti segnalati, invio delle richieste, registro.

use super::fetch::{build_client, fetch_page, fetch_robots};
use super::host::RobotsState;
use super::{CrawlConfig, Crawler, Job, Outcome};
use crate::store::{self, DbMsg, ST_QUEUED, ST_SKIPPED, ST_STORED};
use crate::urlnorm;
use anyhow::{Context, Result};
use std::collections::{BinaryHeap, HashMap, HashSet};
use tokio::sync::mpsc;
use tokio::time::{Duration, Instant};
use tracing::{info, warn};
use url::Url;

pub async fn run(cfg: CrawlConfig) -> Result<()> {
    std::fs::create_dir_all(&cfg.data)?;
    let db_path = cfg.data.join("crawl.db");
    let conn = store::open(&db_path).context("apertura archivio")?;
    let (rows, stored) = store::load_state(&conn)?;
    let lang_stats = store::load_lang_stats(&conn)?;
    drop(conn);
    let (db, writer) = store::spawn_writer(db_path)?;
    let client = build_client()?;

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
        if c.host_mut(&host).lang_guess.is_none() {
            c.host_mut(&host).lang_guess = urlnorm::guess_lang(&url);
        }
        if r.status == ST_QUEUED {
            c.enqueue(Job { id: r.id, url, depth: r.depth }, &host);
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
        let host = urlnorm::host_key(&u);
        c.host_mut(&host).suggested = true;
        suggested_ok += 1;
        match c.seen.get(u.as_str()).copied() {
            None => {
                c.add_url(u, 0, true, None);
            }
            Some(id) => {
                let status = row_status.get(&id).copied().unwrap_or(ST_QUEUED);
                if status == ST_QUEUED {
                    // Già in coda: la coda del sito segnalato passa comunque in testa.
                    c.schedule(&host);
                    continue;
                }
                if status == ST_STORED {
                    c.refetch.insert(id);
                }
                c.fetched_final.remove(u.as_str());
                let max_per_host = c.cfg.max_per_host;
                let h = c.host_mut(&host);
                // Un posto libero c'è sempre per la pagina segnalata, anche a sito pieno.
                h.taken = h.taken.min(max_per_host.saturating_sub(1));
                h.queue.push_front(Job { id, url: u, depth: 0 });
                c.queued += 1;
                c.schedule(&host);
            }
        }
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

    let (otx, mut orx) = mpsc::unbounded_channel::<Outcome>();
    let mut inflight = 0usize;
    let mut inflight_pages = 0usize;
    let mut stopping = false;
    let ctrlc = tokio::signal::ctrl_c();
    tokio::pin!(ctrlc);
    let started = Instant::now();
    let start_stored = c.stored;
    let mut last_log = Instant::now();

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
                        tokio::spawn(async move {
                            let (robot, reachable) = fetch_robots(client, origin).await;
                            let _ = otx.send(Outcome::Robots { host, robot, reachable });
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
                            let _ = c.db.send(DbMsg::Done { id: job.id, status: ST_SKIPPED, page: None, links: vec![] });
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
                            let result = fetch_page(client, job.url.clone()).await;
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
        }
    }

    info!("lingue: {}", lang_shares(&c.stored_by_lang, c.stored));
    let Crawler { db, stored, hosts, errors, .. } = c;
    drop(db);
    writer.join().map_err(|_| anyhow::anyhow!("thread di scrittura terminato male"))??;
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
