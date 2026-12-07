// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Crawler educato: rispetta robots.txt, una richiesta alla volta per sito con
//! una pausa fra l'una e l'altra, limite di pagine totale e per sito, quota per
//! lingua, siti segnalati. Si interrompe con Ctrl-C e riprende dall'archivio.

mod feeds;
mod fetch;
mod handle;
mod host;
mod registry;
pub(crate) mod reasons;
pub(crate) mod recent;
mod refresh;
pub(crate) mod renew;
mod run;
mod scheduler;
mod setup;
mod sitemap;

pub use fetch::user_agent;
pub(crate) use fetch::fetch_robots;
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

pub(crate) struct Job {
    pub(crate) id: i64,
    pub(crate) url: Url,
    pub(crate) depth: u32,
    /// Ricontrollo di una pagina già archiviata: quando era stata scaricata.
    pub(crate) refresh: Option<i64>,
    /// Data nota prima di scaricare la pagina (sitemap, feed), se c'è.
    pub(crate) date: Option<i64>,
    /// Sostituzione in un sito pieno (vedi renew): non conta nel limite per sito.
    pub(crate) renew: bool,
}

impl Job {
    pub(crate) fn new(id: i64, url: Url, depth: u32) -> Self {
        Job { id, url, depth, refresh: None, date: None, renew: false }
    }

    /// Data della pagina prima di scaricarla: dalla sitemap o dal feed, altrimenti dall'indirizzo.
    pub(crate) fn hint_date(&self) -> Option<i64> {
        self.date.or_else(|| recent::url_date(&self.url))
    }
}

pub(crate) struct Fetched {
    pub(crate) final_url: Url,
    pub(crate) status: u16,
    pub(crate) parsed: Option<Parsed>,
}

pub(crate) enum Outcome {
    /// robots.txt letto; con le pagine delle sitemap e, per i siti segnalati, i
    /// feed trovati con le loro voci (indirizzo, data).
    Robots { host: String, robot: Option<Robot>, reachable: bool, sitemap: Vec<(Url, Option<i64>)>, feeds: Vec<(Url, Vec<(Url, Option<i64>)>)> },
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
    /// Indirizzi registrati e non ancora visitati (in memoria e nell'archivio).
    pub(crate) frontier: usize,
    pub(crate) errors: usize,
    /// Sostituzioni nei siti pieni, per sito (caricate dall'archivio alla prima occorrenza).
    pub(crate) renewals: HashMap<String, renew::Renewal>,
    /// Lettura dell'archivio per il rinnovo dei siti pieni (None nei test senza archivio).
    pub(crate) archive: Option<rusqlite::Connection>,
    /// Lista dei tracker per contarli in ogni pagina (None: spenta o non scaricata).
    pub(crate) trackers: Option<std::sync::Arc<crate::trackers::List>>,
}
