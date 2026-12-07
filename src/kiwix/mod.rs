// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Kiwix content: Wikipedia and the other Wikimedia projects in ZIM files
//! (scandaglio kiwix). Packages are chosen from the Kiwix OPDS catalog
//! (kiwix.packages, tab in Crawl and index); the job downloads new ones or
//! those with a newer version (resumable, with SHA-256 check), imports their
//! articles into the store with their real address (https://it.wikipedia.org/wiki/…)
//! and removes the pages of packages no longer chosen. Package pages have the
//! origin "kiwix:<package>": they do not count toward the crawler limits and
//! are not rechecked on the sites (they are updated with the new package).

pub mod catalog;
mod import;

pub use catalog::{Catalog, Entry, PROJECTS};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use tracing::info;

pub fn dir(data: &Path) -> PathBuf {
    data.join("kiwix")
}

/// Origin of a package's pages in the store (urls.origin).
pub fn origin(package: &str) -> String {
    format!("kiwix:{package}")
}

/// State of an imported package.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Imported {
    /// Version (file date, "2026-11") and name of the ZIM file.
    pub version: String,
    pub file: String,
    pub imported_at: i64,
    pub pages: usize,
    /// Prefix of the article addresses (https://it.wikipedia.org/wiki/) and of
    /// their paths in the file, for "Read offline".
    #[serde(default)]
    pub url_prefix: String,
    #[serde(default)]
    pub zim_prefix: String,
}

/// Imported packages (data/kiwix/stato.json).
#[derive(Serialize, Deserialize, Default, Debug)]
pub struct State {
    pub packages: BTreeMap<String, Imported>,
}

impl State {
    pub fn path(data: &Path) -> PathBuf {
        dir(data).join("stato.json")
    }

    pub fn load(data: &Path) -> State {
        std::fs::read_to_string(Self::path(data)).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    fn save(&self, data: &Path) -> Result<()> {
        std::fs::create_dir_all(dir(data))?;
        std::fs::write(Self::path(data), serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}

/// The job: aligns the store with the chosen packages.
pub async fn run(data: &Path) -> Result<()> {
    let cfg = crate::config::current();
    let chosen: Vec<String> = cfg.kiwix.packages.iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
    let mut state = State::load(data);
    let db = data.join("crawl.db");

    // Packages no longer chosen: remove their pages.
    let gone: Vec<String> = state.packages.keys().filter(|p| !chosen.contains(p)).cloned().collect();
    for p in gone {
        let (db2, o) = (db.clone(), origin(&p));
        let n = tokio::task::spawn_blocking(move || import::remove(&db2, &o)).await??;
        info!("kiwix {p}: removed, {n} fewer pages");
        state.packages.remove(&p);
        state.save(data)?;
    }
    if chosen.is_empty() {
        info!("kiwix: no packages chosen");
        return Ok(());
    }
    let catalog = Catalog::fresh(data, &cfg.kiwix.catalog).await?;
    let client = crate::maps::fetch::client()?;
    for p in &chosen {
        let Some(e) = catalog.find(p) else {
            tracing::warn!("kiwix {p}: not in the catalog");
            continue;
        };
        if state.packages.get(p).is_some_and(|s| s.version == e.version()) {
            info!("kiwix {p}: already imported ({})", e.version());
            continue;
        }
        let file = dir(data).join(e.file_name());
        if !file.exists() {
            info!("kiwix {p}: downloading {} ({} MB)", e.url, e.size >> 20);
            std::fs::create_dir_all(dir(data))?;
            crate::maps::fetch::download(&client, &e.url, &file, "kiwix").await?;
            // SHA-256 digest from the mirror's metalink: a corrupt file is not imported.
            match catalog::sha256_of(&client, &e.url).await {
                Ok(Some(want)) => {
                    let f = file.clone();
                    let got = tokio::task::spawn_blocking(move || catalog::sha256_file(&f)).await??;
                    if got != want {
                        let _ = std::fs::remove_file(&file);
                        anyhow::bail!("kiwix {p}: SHA-256 digest differs from the published one, file deleted");
                    }
                    info!("kiwix {p}: SHA-256 digest verified");
                }
                Ok(None) => tracing::warn!("kiwix {p}: digest not published, file not verified"),
                Err(e) => tracing::warn!("kiwix {p}: digest not read ({e:#}), file not verified"),
            }
        }
        let (db2, f, o, min) = (db.clone(), file.clone(), origin(p), cfg.kiwix.min_text_chars);
        let (pages, map) = tokio::task::spawn_blocking(move || import::import(&db2, &f, &o, min)).await?.with_context(|| format!("importing {p}"))?;
        info!("kiwix {p}: {pages} pages in the store");
        state.packages.insert(p.clone(), Imported { version: e.version(), file: e.file_name(), imported_at: chrono::Utc::now().timestamp(), pages, url_prefix: map.url_prefix, zim_prefix: map.zim_prefix });
        state.save(data)?;
        // The file is needed for "Read offline": it is deleted only if not kept.
        if !cfg.kiwix.keep_files {
            let _ = std::fs::remove_file(&file);
        }
    }
    Ok(())
}
