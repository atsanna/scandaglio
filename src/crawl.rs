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
    /// Quota massima di una lingua sulle pagine archiviate (0–1; 1 = nessuna quota).
    pub max_lang_share: f64,
    /// Lingue da visitare per prime.
    pub favor_langs: Vec<String>,
    /// Siti o pagine segnalati: visitati per primi a ogni avvio, oltre il limite
    /// di pagine e fuori dalla quota per lingua; la pagina segnalata è sempre riscaricata.
    pub suggest: Vec<String>,
}

/// Sotto questo numero di pagine archiviate la quota per lingua non scatta.
const LANG_QUOTA_WARMUP: usize = 300;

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
    /// Lingua stimata dall'indirizzo o dalla pagina che ha portato qui.
    lang_guess: Option<String>,
    /// Lingue delle pagine già archiviate di questo sito.
    lang_counts: HashMap<String, u32>,
    /// Sito segnalato nella configurazione.
    suggested: bool,
}

impl HostState {
    /// Lingua del sito: quella più frequente fra le pagine viste, altrimenti la stima.
    fn lang(&self) -> Option<&str> {
        self.lang_counts
            .iter()
            .max_by_key(|(l, n)| (**n, std::cmp::Reverse((*l).clone())))
            .map(|(l, _)| l.as_str())
            .or(self.lang_guess.as_deref())
    }
}

/// Code dei siti pronti: segnalati, lingue favorite, normali, lingue oltre la quota.
#[derive(Clone, Copy)]
enum Lane {
    Suggested,
    Favored,
    Normal,
    Capped,
}

type ReadyHeap = BinaryHeap<Reverse<(Instant, u64, String)>>;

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
    suggested: ReadyHeap,
    favored: ReadyHeap,
    normal: ReadyHeap,
    capped: ReadyHeap,
    seq: u64,
    next_id: i64,
    stored: usize,
    stored_by_lang: HashMap<String, usize>,
    /// Pagine segnalate già in archivio: riscaricarle non aumenta il conteggio.
    refetch: HashSet<i64>,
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
            lang_guess: None,
            lang_counts: HashMap::new(),
            suggested: false,
        })
    }

    fn heap_mut(&mut self, lane: Lane) -> &mut ReadyHeap {
        match lane {
            Lane::Suggested => &mut self.suggested,
            Lane::Favored => &mut self.favored,
            Lane::Normal => &mut self.normal,
            Lane::Capped => &mut self.capped,
        }
    }

    fn heaps_empty(&self) -> bool {
        self.suggested.is_empty() && self.favored.is_empty() && self.normal.is_empty() && self.capped.is_empty()
    }

    fn next_ready_at(&self) -> Option<Instant> {
        [&self.suggested, &self.favored, &self.normal, &self.capped]
            .iter()
            .filter_map(|h| h.peek().map(|Reverse((at, _, _))| *at))
            .min()
    }

    /// La lingua del sito ha già superato la sua quota?
    fn over_cap(&self, host: &str) -> bool {
        if self.cfg.max_lang_share >= 1.0 || self.stored < LANG_QUOTA_WARMUP {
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
    fn pick(&mut self, now: Instant, only_suggested: bool) -> Option<String> {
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
    fn schedule(&mut self, host: &str) {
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
    fn add_url(&mut self, url: Url, depth: u32, enqueue: bool, src_lang: Option<&str>) -> i64 {
        if let Some(&id) = self.seen.get(url.as_str()) {
            return id;
        }
        let id = self.next_id;
        self.next_id += 1;
        let host = urlnorm::host_key(&url);
        self.seen.insert(url.as_str().to_string(), id);
        let _ = self.db.send(DbMsg::Url { id, url: url.as_str().to_string(), host: host.clone(), depth });
        let h = self.host_mut(&host);
        if h.lang_guess.is_none() {
            h.lang_guess = urlnorm::guess_lang(&url).or_else(|| src_lang.filter(|l| !l.is_empty()).map(String::from));
        }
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
                self.handle_page(&host, job, result);
                self.finish_host(&host);
            }
        }
    }

    fn handle_page(&mut self, host: &str, job: Job, result: Result<Fetched, String>) {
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
                self.add_url(c.clone(), job.depth, true, Some(&p.lang));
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
                    self.add_url(l.url, job.depth + 1, true, Some(&p.lang))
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
        let suggested = self.hosts.get(host).is_some_and(|h| h.suggested);
        let refetch = self.refetch.remove(&job.id);
        if indexable && (self.stored < self.cfg.max_pages || suggested) {
            if !refetch {
                self.stored += 1;
            }
            if !p.lang.is_empty() && !refetch {
                *self.stored_by_lang.entry(p.lang.clone()).or_default() += 1;
                *self.host_mut(host).lang_counts.entry(p.lang.clone()).or_default() += 1;
            }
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
fn lang_shares(by_lang: &HashMap<String, usize>, total: usize) -> String {
    let mut v: Vec<(&String, &usize)> = by_lang.iter().collect();
    v.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    v.iter()
        .take(8)
        .map(|(l, n)| format!("{l} {:.0}%", **n as f64 * 100.0 / total.max(1) as f64))
        .collect::<Vec<_>>()
        .join(" · ")
}
