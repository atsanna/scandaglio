// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Polite crawler: honours robots.txt, one request at a time per site with a
//! pause between them, total and per-site page limits, per-language quota,
//! suggested sites. Stops with Ctrl-C and resumes from the store.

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
    /// Maximum share of one language among stored pages (0–1; 1 = no quota).
    pub max_lang_share: f64,
    /// Languages to visit first.
    pub favor_langs: Vec<String>,
    /// Suggested sites or pages: visited first at every start, beyond the page
    /// limit and outside the language quota; the suggested page is always refetched.
    pub suggest: Vec<String>,
    /// Refresh mode: rechecks old pages, reads feeds, cleans up.
    pub refresh: Option<crate::config::RefreshSection>,
}

pub(crate) struct Job {
    pub(crate) id: i64,
    pub(crate) url: Url,
    pub(crate) depth: u32,
    /// Recheck of an already stored page: when it was fetched.
    pub(crate) refresh: Option<i64>,
    /// Date known before fetching the page (sitemap, feed), if any.
    pub(crate) date: Option<i64>,
    /// Replacement in a full site (see renew): does not count toward the per-site limit.
    pub(crate) renew: bool,
}

impl Job {
    pub(crate) fn new(id: i64, url: Url, depth: u32) -> Self {
        Job { id, url, depth, refresh: None, date: None, renew: false }
    }

    /// Date of the page before fetching it: from the sitemap or feed, otherwise from the address.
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
    /// robots.txt read; with the sitemap pages and, for suggested sites, the
    /// feeds found with their entries (address, date).
    /// `retry`: the site did not answer (network or server error), worth trying again later.
    Robots { host: String, robot: Option<Robot>, reachable: bool, retry: bool, sitemap: Vec<(Url, Option<i64>)>, feeds: Vec<(Url, Vec<(Url, Option<i64>)>)> },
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
    /// Suggested pages already in the store: refetching them does not increase the count.
    pub(crate) refetch: HashSet<i64>,
    pub(crate) queued: usize,
    /// Addresses registered and not yet visited (in memory and in the store).
    pub(crate) frontier: usize,
    pub(crate) errors: usize,
    /// Replacements in full sites, per site (loaded from the store when first needed).
    pub(crate) renewals: HashMap<String, renew::Renewal>,
    /// Store reader for renewing full sites (None in tests without a store).
    pub(crate) archive: Option<rusqlite::Connection>,
    /// Sites waiting to read robots.txt while the slots for it are taken
    /// (at most half of crawl.concurrency: pages keep coming meanwhile).
    pub(crate) robots_wait: std::collections::VecDeque<String>,
    /// Tracker list to count them on each page (None: disabled or not downloaded).
    pub(crate) trackers: Option<std::sync::Arc<crate::trackers::List>>,
}
