// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Searches kept in memory for a few minutes (server.cache_entries,
//! server.cache_secs): the same search repeated, or the page reloaded, does not
//! redo the work. Cleared when the index, weights or configuration change.

use super::state::AppState;
use crate::search::{Results, SearchOptions};
use anyhow::Result;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct SearchCache {
    map: Mutex<HashMap<String, (Instant, Results)>>,
}

impl SearchCache {
    fn get(&self, key: &str, ttl: Duration) -> Option<Results> {
        let map = self.map.lock().unwrap();
        map.get(key).filter(|(at, _)| at.elapsed() < ttl).map(|(_, r)| r.clone())
    }

    fn put(&self, key: String, r: &Results, cap: usize, ttl: Duration) {
        let mut map = self.map.lock().unwrap();
        if map.len() >= cap {
            map.retain(|_, (at, _)| at.elapsed() < ttl);
        }
        if map.len() >= cap {
            // Still full: drop the older half.
            let mut ages: Vec<Instant> = map.values().map(|(at, _)| *at).collect();
            ages.sort_unstable();
            let cut = ages[ages.len() / 2];
            map.retain(|_, (at, _)| *at > cut);
        }
        map.insert(key, (Instant::now(), r.clone()));
    }

    pub fn clear(&self) {
        self.map.lock().unwrap().clear();
    }
}

impl AppState {
    /// Search through the cache; the real work runs off the server thread.
    pub(crate) async fn search(self: &Arc<Self>, q: String, opts: SearchOptions) -> Result<Results> {
        let cfg = crate::config::current();
        let (cap, ttl) = (cfg.server.cache_entries, Duration::from_secs(cfg.server.cache_secs));
        let key = format!("{q}\u{1}{opts:?}");
        if cap > 0 {
            if let Some(r) = self.cache.get(&key, ttl) {
                return Ok(r);
            }
        }
        let e = self.engine();
        let res = tokio::task::spawn_blocking(move || e.search(&q, &opts)).await??;
        if cap > 0 {
            self.cache.put(key, &res, cap, ttl);
        }
        Ok(res)
    }
}
