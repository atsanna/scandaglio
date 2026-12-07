// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Archive counts computed in the background: with millions of URLs each
//! count takes seconds, so the Overview and Sites pages read the latest
//! snapshot (refreshed every 2 minutes) instead of waiting.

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
    /// When it was taken (Unix seconds).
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

/// Takes the snapshot now and then every 2 minutes; also prepares the index's per-site statistics.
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
