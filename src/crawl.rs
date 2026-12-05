//! Crawler educato: rispetta robots.txt, una richiesta alla volta per host con
//! una pausa fra l'una e l'altra, limite di pagine totale e per host.
//! Si può interrompere con Ctrl-C e riprendere: lo stato è nell'archivio SQLite.

use crate::parse::{self, Parsed};
use crate::store::{self, DbMsg, PageRec, ST_DUPLICATE, ST_QUEUED, ST_SKIPPED, ST_STORED};
use crate::text;
use crate::urlnorm;
use anyhow::{Context, Result};
use reqwest::header::{HeaderMap, HeaderValue, ACCEPT, CONTENT_TYPE};
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::sync::Arc;
use std::time::Duration;
use texting_robots::Robot;
use tokio::sync::mpsc;
use tokio::time::Instant;
use tracing::{debug, info, warn};
use url::Url;

pub const USER_AGENT: &str = "ScandaglioBot/0.1 (motore di ricerca sperimentale)";
const ROBOTS_AGENT: &str = "ScandaglioBot";
const MAX_BODY: usize = 3 * 1024 * 1024;
const MIN_BODY_CHARS: usize = 30;

pub struct CrawlConfig {
    pub data: PathBuf,
    pub seeds: Vec<String>,
    pub max_pages: usize,
    pub max_per_host: usize,
    pub concurrency: usize,
    pub delay: Duration,
    pub max_depth: u32,
}

struct Job {
    id: i64,
    url: Url,
    depth: u32,
}

enum RobotsState {
    Unknown,
    Fetching,
    Ready(Option<Arc<Robot>>),
}

struct HostState {
    queue: VecDeque<Job>,
    robots: RobotsState,
    next_at: Instant,
    delay: Duration,
    taken: usize,
    busy: bool,
    scheduled: bool,
    dead: bool,
}

struct Fetched {
    final_url: Url,
    status: u16,
    parsed: Option<Parsed>,
}

enum Outcome {
    Robots { host: String, robot: Option<Robot>, reachable: bool },
    Page { host: String, job: Job, result: Result<Fetched, String> },
}

struct Crawler {
    cfg: CrawlConfig,
    db: Sender<DbMsg>,
    seen: HashMap<String, i64>,
    fetched_final: HashSet<String>,
    hosts: HashMap<String, HostState>,
    heap: BinaryHeap<Reverse<(Instant, u64, String)>>,
    seq: u64,
    next_id: i64,
    stored: usize,
    queued: usize,
    errors: usize,
}

impl Crawler {
    fn host_mut(&mut self, host: &str) -> &mut HostState {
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
        })
    }

    /// Mette l'host nella coda dei pronti, se ha lavoro da fare.
    fn schedule(&mut self, host: &str) {
        let max_per_host = self.cfg.max_per_host;
        let Some(h) = self.hosts.get_mut(host) else { return };
        if h.scheduled || h.busy || h.dead || h.queue.is_empty() || h.taken >= max_per_host {
            return;
        }
        h.scheduled = true;
        self.seq += 1;
        self.heap.push(Reverse((h.next_at, self.seq, host.to_string())));
    }

    /// Registra un URL; lo mette in coda se c'è posto. Restituisce il suo id.
    fn add_url(&mut self, url: Url, depth: u32, enqueue: bool) -> i64 {
        if let Some(&id) = self.seen.get(url.as_str()) {
            return id;
        }
        let id = self.next_id;
        self.next_id += 1;
        let host = urlnorm::host_key(&url);
        self.seen.insert(url.as_str().to_string(), id);
        let _ = self.db.send(DbMsg::Url { id, url: url.as_str().to_string(), host: host.clone(), depth });
        if enqueue {
            self.enqueue(Job { id, url, depth }, &host);
        }
        id
    }

    fn enqueue(&mut self, job: Job, host: &str) {
        let cap = self.cfg.max_per_host * 3;
        let max_per_host = self.cfg.max_per_host;
        let h = self.host_mut(host);
        if h.dead || h.taken >= max_per_host || h.queue.len() >= cap {
            return;
        }
        h.queue.push_back(job);
        self.queued += 1;
        self.schedule(host);
    }

    fn finish_host(&mut self, host: &str) {
        if let Some(h) = self.hosts.get_mut(host) {
            h.busy = false;
            h.next_at = Instant::now() + h.delay;
        }
        self.schedule(host);
    }

    fn handle(&mut self, o: Outcome) {
        match o {
            Outcome::Robots { host, robot, reachable } => {
                let min_delay = self.cfg.delay;
                let mut dropped = 0;
                {
                    let h = self.host_mut(&host);
                    if !reachable {
                        h.dead = true;
                        dropped = h.queue.len();
                        h.queue.clear();
                    } else {
                        if let Some(d) = robot.as_ref().and_then(|r| r.delay) {
                            h.delay = min_delay.max(Duration::from_secs_f32(d.clamp(0.0, 10.0)));
                        }
                        h.robots = RobotsState::Ready(robot.map(Arc::new));
                    }
                }
                if !reachable {
                    self.queued -= dropped;
                    debug!("host irraggiungibile: {host}");
                }
                self.finish_host(&host);
            }
            Outcome::Page { host, job, result } => {
                self.handle_page(job, result);
                self.finish_host(&host);
            }
        }
    }

    fn handle_page(&mut self, job: Job, result: Result<Fetched, String>) {
        let f = match result {
            Ok(f) => f,
            Err(e) => {
                self.errors += 1;
                debug!("errore {}: {e}", job.url);
                let _ = self.db.send(DbMsg::Done { id: job.id, status: ST_SKIPPED, page: None, links: vec![] });
                return;
            }
        };
        let skip = |s: &mut Self| {
            let _ = s.db.send(DbMsg::Done { id: job.id, status: ST_SKIPPED, page: None, links: vec![] });
        };
        let Some(p) = f.parsed else { return skip(self) };

        // Stessa pagina raggiunta per un'altra strada (redirect).
        if !self.fetched_final.insert(f.final_url.as_str().to_string()) {
            let _ = self.db.send(DbMsg::Done { id: job.id, status: ST_DUPLICATE, page: None, links: vec![] });
            return;
        }

        // L'URL canonico dichiarato è un altro, sullo stesso host: scarichiamo quello.
        if let Some(c) = &p.canonical {
            if c != &f.final_url
                && c != &job.url
                && c.host_str() == f.final_url.host_str()
                && !self.fetched_final.contains(c.as_str())
                && !self.seen.contains_key(c.as_str())
            {
                self.add_url(c.clone(), job.depth, true);
                let _ = self.db.send(DbMsg::Done { id: job.id, status: ST_DUPLICATE, page: None, links: vec![] });
                return;
            }
        }

        let mut links: HashMap<i64, String> = HashMap::new();
        if !p.nofollow {
            let follow = job.depth < self.cfg.max_depth;
            for l in p.links {
                if l.nofollow {
                    continue;
                }
                let id = if follow {
                    self.add_url(l.url, job.depth + 1, true)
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

        let indexable = !p.noindex && p.body.chars().count() >= MIN_BODY_CHARS;
        if indexable && self.stored < self.cfg.max_pages {
            self.stored += 1;
            let rec = PageRec {
                final_url: f.final_url.as_str().to_string(),
                simhash: text::simhash(&p.body),
                title: p.title,
                description: p.description,
                headings: p.headings,
                body: p.body,
                lang: p.lang,
                http_status: f.status,
            };
            let _ = self.db.send(DbMsg::Done { id: job.id, status: ST_STORED, page: Some(rec), links });
        } else {
            let _ = self.db.send(DbMsg::Done { id: job.id, status: ST_SKIPPED, page: None, links });
        }
    }
}

fn build_client() -> Result<reqwest::Client> {
    let mut headers = HeaderMap::new();
    headers.insert(
        ACCEPT,
        HeaderValue::from_static("text/html,application/xhtml+xml;q=0.9,*/*;q=0.1"),
    );
    Ok(reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .default_headers(headers)
        .timeout(Duration::from_secs(20))
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::limited(5))
        .pool_max_idle_per_host(2)
        .build()?)
}

async fn read_capped(mut resp: reqwest::Response, cap: usize) -> Result<Vec<u8>, String> {
    let mut body = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|e| e.to_string())? {
        body.extend_from_slice(&chunk);
        if body.len() > cap {
            break;
        }
    }
    Ok(body)
}

async fn fetch_robots(client: reqwest::Client, origin: String) -> (Option<Robot>, bool) {
    let url = format!("{origin}/robots.txt");
    let resp = match client.get(&url).timeout(Duration::from_secs(15)).send().await {
        Ok(r) => r,
        Err(_) => return (None, false),
    };
    let status = resp.status();
    if status.is_success() {
        match read_capped(resp, 512 * 1024).await {
            Ok(b) => (Robot::new(ROBOTS_AGENT, &b).ok(), true),
            Err(_) => (None, true),
        }
    } else if status.is_server_error() {
        // Server in errore: per prudenza il sito va considerato chiuso.
        (None, false)
    } else {
        // 4xx: nessun robots.txt, tutto permesso.
        (None, true)
    }
}

async fn fetch_page(client: reqwest::Client, url: Url) -> Result<Fetched, String> {
    let resp = client.get(url.clone()).send().await.map_err(|e| e.to_string())?;
    let status = resp.status().as_u16();
    let final_url = resp.url().clone();
    let ctype = resp
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    let is_html = ctype.is_empty() || ctype.contains("text/html") || ctype.contains("xhtml");
    if status != 200 || !is_html || resp.content_length().unwrap_or(0) as usize > MAX_BODY {
        return Ok(Fetched { final_url, status, parsed: None });
    }
    let bytes = read_capped(resp, MAX_BODY).await?;
    let base = final_url.clone();
    let parsed = tokio::task::spawn_blocking(move || {
        let html = parse::decode(&bytes, &ctype);
        parse::parse(&html, &base)
    })
    .await
    .map_err(|e| e.to_string())?;
    Ok(Fetched { final_url, status, parsed: Some(parsed) })
}

pub async fn run(cfg: CrawlConfig) -> Result<()> {
    std::fs::create_dir_all(&cfg.data)?;
    let db_path = cfg.data.join("crawl.db");
    let conn = store::open(&db_path).context("apertura archivio")?;
    let (rows, stored) = store::load_state(&conn)?;
    drop(conn);
    let (db, writer) = store::spawn_writer(db_path)?;
    let client = build_client()?;

    let next_id = rows.iter().map(|r| r.id).max().unwrap_or(0) + 1;
    let mut c = Crawler {
        db,
        seen: HashMap::new(),
        fetched_final: HashSet::new(),
        hosts: HashMap::new(),
        heap: BinaryHeap::new(),
        seq: 0,
        next_id,
        stored,
        queued: 0,
        errors: 0,
        cfg,
    };

    let resumed = !rows.is_empty();
    for r in rows {
        c.seen.insert(r.url.clone(), r.id);
        let Ok(url) = Url::parse(&r.url) else { continue };
        let host = urlnorm::host_key(&url);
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
                c.add_url(u, 0, true);
            }
            None => warn!("seme non valido: {s}"),
        }
    }
    if resumed {
        info!("ripresa: {} pagine già archiviate, {} URL in coda", c.stored, c.queued);
    }
    info!(
        "avvio: obiettivo {} pagine, massimo {} per host, {} richieste in parallelo",
        c.cfg.max_pages, c.cfg.max_per_host, c.cfg.concurrency
    );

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
            while inflight < c.cfg.concurrency && c.stored + inflight_pages < c.cfg.max_pages {
                let Some(Reverse((at, _, _))) = c.heap.peek() else { break };
                if *at > now {
                    break;
                }
                let Reverse((_, _, host)) = c.heap.pop().unwrap();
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

        let done = c.stored >= c.cfg.max_pages || c.heap.is_empty() || stopping;
        if inflight == 0 && done {
            break;
        }

        let wake = c
            .heap
            .peek()
            .map(|Reverse((at, _, _))| *at)
            .unwrap_or_else(|| Instant::now() + Duration::from_secs(1))
            .min(Instant::now() + Duration::from_secs(1));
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
        }
    }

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
