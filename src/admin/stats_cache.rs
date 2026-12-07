// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Conteggi dell'archivio calcolati in background: con milioni di indirizzi
//! ogni conteggio richiede secondi, quindi le pagine Panoramica e Siti leggono
//! l'ultima fotografia (rifatta ogni 2 minuti) invece di aspettare.

use super::data::{self, Counts, SiteRow};
use super::AdminState;
use std::path::Path;
use std::sync::{Arc, RwLock};
use std::time::Duration;

const EVERY: Duration = Duration::from_secs(120);

pub struct Snapshot {
    pub counts: Counts,
    pub sites: Vec<SiteRow>,
    pub per_day: Vec<(String, i64)>,
    pub disk: super::disk::Disk,
    pub trackers: super::trackers_card::Stats,
    /// Quando è stata fatta (secondi Unix).
    pub at: i64,
}

#[derive(Default)]
pub struct StatsCache {
    snap: RwLock<Option<Arc<Snapshot>>>,
}

impl StatsCache {
    pub fn get(&self) -> Option<Arc<Snapshot>> {
        self.snap.read().unwrap().clone()
    }
}

fn compute(db: &Path, data_dir: &Path) -> Option<Snapshot> {
    let c = data::open_ro(db).ok().flatten()?;
    let extra = crate::config::current().admin.disk_dirs.clone();
    Some(Snapshot {
        disk: super::disk::compute(data_dir, crate::config::base_dir(), &extra),
        counts: data::counts(&c).unwrap_or_default(),
        sites: data::sites(&c, "", 300).unwrap_or_default(),
        per_day: data::pages_per_day(&c, 14).unwrap_or_default(),
        trackers: super::trackers_card::compute(&c),
        at: chrono::Utc::now().timestamp(),
    })
}

/// Rifà la fotografia subito e poi ogni 2 minuti; prepara anche le statistiche per sito dell'indice.
pub fn spawn(state: Arc<AdminState>) {
    tokio::spawn(async move {
        loop {
            let st = state.clone();
            let _ = tokio::task::spawn_blocking(move || {
                if let Some(s) = compute(&st.crawl_db(), &st.ctx.data) {
                    *st.stats.snap.write().unwrap() = Some(Arc::new(s));
                }
                if let Some(e) = st.engine() {
                    let _ = e.site_stats();
                }
            })
            .await;
            tokio::time::sleep(EVERY).await;
        }
    });
}
