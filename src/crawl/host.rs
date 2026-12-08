// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! State of each site: queue, robots.txt, delays, language; queues of ready sites.

use super::Job;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, VecDeque};
use std::sync::Arc;
use texting_robots::Robot;
use tokio::time::{Duration, Instant};

pub(crate) enum RobotsState {
    Unknown,
    Fetching,
    Ready(Option<Arc<Robot>>),
}

pub(crate) struct HostState {
    pub(crate) queue: VecDeque<Job>,
    pub(crate) robots: RobotsState,
    pub(crate) next_at: Instant,
    pub(crate) delay: Duration,
    pub(crate) taken: usize,
    /// Addresses registered for this site (queued or already seen).
    pub(crate) known: usize,
    pub(crate) busy: bool,
    pub(crate) scheduled: bool,
    pub(crate) dead: bool,
    /// Language guessed from the address or from the page that led here.
    pub(crate) lang_guess: Option<String>,
    /// Languages of the pages of this site already stored.
    pub(crate) lang_counts: HashMap<String, u32>,
    /// Site suggested in the configuration.
    pub(crate) suggested: bool,
    /// Failed attempts to read robots.txt in this crawl (network or server error).
    pub(crate) robot_tries: u32,
}

impl HostState {
    /// Language of the site: the most frequent among the pages seen, otherwise the guess.
    pub(crate) fn lang(&self) -> Option<&str> {
        self.lang_counts
            .iter()
            .max_by_key(|(l, n)| (**n, std::cmp::Reverse((*l).clone())))
            .map(|(l, _)| l.as_str())
            .or(self.lang_guess.as_deref())
    }
}

/// Queues of ready sites: suggested, favored languages, normal, languages over their quota.
#[derive(Clone, Copy)]
pub(crate) enum Lane {
    Suggested,
    Favored,
    Normal,
    Capped,
}

pub(crate) type ReadyHeap = BinaryHeap<Reverse<(Instant, u64, String)>>;
