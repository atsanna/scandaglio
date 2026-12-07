// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Contenuti di Kiwix: Wikipedia e gli altri progetti Wikimedia in file ZIM
//! (scandaglio kiwix). Dal catalogo OPDS di Kiwix si scelgono i pacchetti
//! (kiwix.packages, scheda in Crawl e indice); il lavoro scarica quelli nuovi o
//! con una versione più recente (con ripresa e verifica SHA-256), ne importa le
//! voci nell'archivio con il loro indirizzo vero (https://it.wikipedia.org/wiki/…)
//! e toglie le pagine dei pacchetti non più scelti. Le pagine dei pacchetti hanno
//! l'origine "kiwix:<pacchetto>": non contano nei limiti del crawler e non si
//! ricontrollano sui siti (si aggiornano col pacchetto nuovo).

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

/// Origine delle pagine di un pacchetto nell'archivio (urls.origin).
pub fn origin(package: &str) -> String {
    format!("kiwix:{package}")
}

/// Stato di un pacchetto importato.
#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Imported {
    /// Versione (data del file, "2026-11") e nome del file ZIM.
    pub version: String,
    pub file: String,
    pub imported_at: i64,
    pub pages: usize,
    /// Inizio degli indirizzi delle voci (https://it.wikipedia.org/wiki/) e dei
    /// loro percorsi nel file, per «Leggi offline».
    #[serde(default)]
    pub url_prefix: String,
    #[serde(default)]
    pub zim_prefix: String,
}

/// Pacchetti importati (data/kiwix/stato.json).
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

/// Il lavoro: allinea l'archivio ai pacchetti scelti.
pub async fn run(data: &Path) -> Result<()> {
    let cfg = crate::config::current();
    let chosen: Vec<String> = cfg.kiwix.packages.iter().map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect();
    let mut state = State::load(data);
    let db = data.join("crawl.db");

    // Pacchetti tolti dalla scelta: via le loro pagine.
    let gone: Vec<String> = state.packages.keys().filter(|p| !chosen.contains(p)).cloned().collect();
    for p in gone {
        let (db2, o) = (db.clone(), origin(&p));
        let n = tokio::task::spawn_blocking(move || import::remove(&db2, &o)).await??;
        info!("kiwix {p}: tolto, {n} pagine in meno");
        state.packages.remove(&p);
        state.save(data)?;
    }
    if chosen.is_empty() {
        info!("kiwix: nessun pacchetto scelto");
        return Ok(());
    }
    let catalog = Catalog::fresh(data, &cfg.kiwix.catalog).await?;
    let client = crate::maps::fetch::client()?;
    for p in &chosen {
        let Some(e) = catalog.find(p) else {
            tracing::warn!("kiwix {p}: non è nel catalogo");
            continue;
        };
        if state.packages.get(p).is_some_and(|s| s.version == e.version()) {
            info!("kiwix {p}: già importato ({})", e.version());
            continue;
        }
        let file = dir(data).join(e.file_name());
        if !file.exists() {
            info!("kiwix {p}: scarico {} ({} MB)", e.url, e.size >> 20);
            std::fs::create_dir_all(dir(data))?;
            crate::maps::fetch::download(&client, &e.url, &file, "kiwix").await?;
            // Impronta SHA-256 dal metalink del mirror: un file guasto non entra.
            match catalog::sha256_of(&client, &e.url).await {
                Ok(Some(want)) => {
                    let f = file.clone();
                    let got = tokio::task::spawn_blocking(move || catalog::sha256_file(&f)).await??;
                    if got != want {
                        let _ = std::fs::remove_file(&file);
                        anyhow::bail!("kiwix {p}: impronta SHA-256 diversa da quella pubblicata, file cancellato");
                    }
                    info!("kiwix {p}: impronta SHA-256 verificata");
                }
                Ok(None) => tracing::warn!("kiwix {p}: impronta non pubblicata, file non verificato"),
                Err(e) => tracing::warn!("kiwix {p}: impronta non letta ({e:#}), file non verificato"),
            }
        }
        let (db2, f, o, min) = (db.clone(), file.clone(), origin(p), cfg.kiwix.min_text_chars);
        let (pages, map) = tokio::task::spawn_blocking(move || import::import(&db2, &f, &o, min)).await?.with_context(|| format!("import di {p}"))?;
        info!("kiwix {p}: {pages} pagine nell'archivio");
        state.packages.insert(p.clone(), Imported { version: e.version(), file: e.file_name(), imported_at: chrono::Utc::now().timestamp(), pages, url_prefix: map.url_prefix, zim_prefix: map.zim_prefix });
        state.save(data)?;
        // Il file serve per «Leggi offline»: si cancella solo se non si tiene.
        if !cfg.kiwix.keep_files {
            let _ = std::fs::remove_file(&file);
        }
    }
    Ok(())
}
