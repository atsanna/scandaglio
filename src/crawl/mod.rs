//! Crawler educato: rispetta robots.txt, una richiesta alla volta per sito con
//! una pausa fra l'una e l'altra, limite di pagine totale e per sito, quota per
//! lingua, siti segnalati. Si interrompe con Ctrl-C e riprende dall'archivio.

mod feeds;
mod fetch;
mod handle;
mod host;
mod registry;
mod refresh;
mod run;
mod scheduler;
mod setup;
mod sitemap;

pub use fetch::USER_AGENT;
pub use run::run;

use crate::parse::Parsed;
use crate::store::DbMsg;
use host::{HostState, ReadyHeap};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::mpsc::Sender;
use std::time::Duration;
use texting_robots::Robot;
use url::Url;

pub(crate) const MIN_BODY_CHARS: usize = 30;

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
    /// Modalità aggiornamento: ricontrolla le pagine vecchie, legge i feed, pulisce.
    pub refresh: Option<crate::config::RefreshSection>,
}

/// Sotto questo numero di pagine archiviate la quota per lingua non scatta.
pub(crate) const LANG_QUOTA_WARMUP: usize = 300;

pub(crate) struct Job {
    pub(crate) id: i64,
    pub(crate) url: Url,
    pub(crate) depth: u32,
    /// Ricontrollo di una pagina già archiviata: quando era stata scaricata.
    pub(crate) refresh: Option<i64>,
}

pub(crate) struct Fetched {
    pub(crate) final_url: Url,
    pub(crate) status: u16,
    pub(crate) parsed: Option<Parsed>,
}

pub(crate) enum Outcome {
    Robots { host: String, robot: Option<Robot>, reachable: bool, sitemap: Vec<Url> },
    Page { host: String, job: Job, result: Result<Fetched, String> },
}

pub(crate) struct Crawler {
    pub(crate) cfg: CrawlConfig,
    pub(crate) db: Sender<DbMsg>,
    pub(crate) seen: HashMap<String, i64>,
    pub(crate) fetched_final: HashSet<String>,
    pub(crate) hosts: HashMap<String, HostState>,
    pub(crate) suggested: ReadyHeap,
    pub(crate) favored: ReadyHeap,
    pub(crate) normal: ReadyHeap,
    pub(crate) capped: ReadyHeap,
    pub(crate) seq: u64,
    pub(crate) next_id: i64,
    pub(crate) stored: usize,
    pub(crate) stored_by_lang: HashMap<String, usize>,
    /// Pagine segnalate già in archivio: riscaricarle non aumenta il conteggio.
    pub(crate) refetch: HashSet<i64>,
    pub(crate) queued: usize,
    pub(crate) errors: usize,
}
