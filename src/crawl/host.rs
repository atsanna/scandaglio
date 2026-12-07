// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Stato di ogni sito: coda, robots.txt, pause, lingua; code dei siti pronti.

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
    /// Indirizzi registrati per questo sito (in coda o già visti).
    pub(crate) known: usize,
    pub(crate) busy: bool,
    pub(crate) scheduled: bool,
    pub(crate) dead: bool,
    /// Lingua stimata dall'indirizzo o dalla pagina che ha portato qui.
    pub(crate) lang_guess: Option<String>,
    /// Lingue delle pagine già archiviate di questo sito.
    pub(crate) lang_counts: HashMap<String, u32>,
    /// Sito segnalato nella configurazione.
    pub(crate) suggested: bool,
}

impl HostState {
    /// Lingua del sito: quella più frequente fra le pagine viste, altrimenti la stima.
    pub(crate) fn lang(&self) -> Option<&str> {
        self.lang_counts
            .iter()
            .max_by_key(|(l, n)| (**n, std::cmp::Reverse((*l).clone())))
            .map(|(l, _)| l.as_str())
            .or(self.lang_guess.as_deref())
    }
}

/// Code dei siti pronti: segnalati, lingue favorite, normali, lingue oltre la quota.
#[derive(Clone, Copy)]
pub(crate) enum Lane {
    Suggested,
    Favored,
    Normal,
    Capped,
}

pub(crate) type ReadyHeap = BinaryHeap<Reverse<(Instant, u64, String)>>;
