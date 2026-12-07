// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Mappe in locale: tile vettoriali OpenStreetMap estratte dal planet di
//! Protomaps (ODbL), luoghi da GeoNames (CC BY 4.0), MapLibre GL JS e font, tutto
//! in data/mappe/ e servito dal nostro server (nessuna risorsa esterna).

pub mod assets;
pub mod extract;
pub mod fetch;
pub mod packages;
pub mod ortho;
pub mod places;
pub mod names;
pub mod pois;
pub mod addresses;
pub mod satellite;
pub mod pmtiles;
pub mod serve;
pub mod style;
pub mod terrain;
pub mod updates;

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use tracing::info;

pub const DIR: &str = "mappe";
const BUILDS: &str = "https://build-metadata.protomaps.dev/builds.json";

pub fn dir(data: &Path) -> PathBuf {
    data.join(DIR)
}

/// Indirizzo dell'ultima build del planet nello schema v4 di Protomaps.
pub(crate) async fn latest_planet() -> Result<String> {
    let client = reqwest::Client::builder().user_agent(crate::crawl::user_agent()).build()?;
    let builds: serde_json::Value = client.get(BUILDS).send().await?.error_for_status()?.json().await?;
    let key = builds
        .as_array()
        .context("elenco delle build non valido")?
        .iter()
        .rev()
        .find(|b| b["version"].as_str().is_some_and(|v| v.starts_with('4')))
        .and_then(|b| b["key"].as_str())
        .context("nessuna build v4 nell'elenco")?
        .to_string();
    Ok(format!("https://build.protomaps.com/{key}"))
}

/// Scarica ciò che manca dei pacchetti scelti (maps.packages), toglie quelli non
/// più scelti, rifà i luoghi. `only`: "tile", "luoghi" o "file"; `refresh`
/// riscarica anche i pacchetti già presenti (aggiornamento alla build più recente).
pub async fn download(data: &Path, only: Option<&str>, refresh: bool) -> Result<()> {
    let cfg = crate::config::current();
    let m = &cfg.maps;
    let d = dir(data);
    std::fs::create_dir_all(packages::tiles_dir(data))?;
    let selected: Vec<&packages::Package> = m.packages.iter().filter_map(|c| packages::find(c)).collect();
    for c in m.packages.iter().filter(|c| packages::find(c).is_none()) {
        tracing::warn!("mappe: pacchetto sconosciuto {c}");
    }
    let want = |p: &str| only.is_none_or(|o| o == p);
    if want("file") {
        assets::download(&d).await?;
    }
    if want("tile") {
        // Archivio unico delle prime versioni: diventa il pacchetto Italia.
        let legacy = d.join("tiles.db");
        if legacy.exists() && !packages::file(data, "IT").exists() {
            std::fs::rename(&legacy, packages::file(data, "IT"))?;
            info!("mappe: tiles.db diventa il pacchetto IT");
        }
        let mut url = m.planet.trim().to_string();
        let world = packages::file(data, packages::WORLD);
        let todo: Vec<&&packages::Package> = selected.iter().filter(|p| refresh || !packages::file(data, p.code).exists()).collect();
        if (refresh || !world.exists() || !todo.is_empty()) && url.is_empty() {
            url = latest_planet().await?;
        }
        if refresh || !world.exists() {
            info!("mappe: mondo fino a z{} da {url}", m.world_max_zoom);
            let (n, bytes) = extract::extract(&url, &world, None, Some(m.world_max_zoom), m.world_max_zoom).await?;
            info!("mappe: mondo, {n} tile, {} MB", bytes >> 20);
        }
        for p in todo {
            info!("mappe: pacchetto {} fino a z{} da {url}", p.code, m.max_zoom);
            let (n, bytes) = extract::extract(&url, &packages::file(data, p.code), Some(p.area()), None, m.max_zoom).await?;
            info!("mappe: pacchetto {}, {n} tile, {} MB", p.code, bytes >> 20);
        }
        for p in packages::downloaded(data) {
            if !selected.iter().any(|s| s.code == p.code) {
                std::fs::remove_file(packages::file(data, p.code))?;
                info!("mappe: tolto il pacchetto {}", p.code);
            }
        }
    }
    // Immagini satellitari (maps.satellite): solo su richiesta, è il passo più lungo.
    if (want("satellite") && only.is_some()) || (only.is_none() && m.satellite) {
        for p in &selected {
            if refresh || !satellite::file(data, p.code).exists() {
                satellite::build(data, p).await?;
            }
        }
    }
    if want("tile") || want("satellite") {
        for p in packages::CATALOG {
            let f = satellite::file(data, p.code);
            let dropped = !selected.iter().any(|s| s.code == p.code) || (!m.satellite && only.is_none());
            if f.exists() && dropped {
                std::fs::remove_file(&f)?;
                info!("mappe: tolte le immagini satellitari di {}", p.code);
            }
        }
    }
    // Terreno per la vista 3D (maps.terrain).
    if want("terreno") && (only.is_some() || m.terrain) {
        for p in &selected {
            if refresh || !terrain::file(data, p.code).exists() {
                terrain::build(data, p, m.terrain_max_zoom).await?;
            }
        }
    }
    if want("tile") || want("terreno") {
        for p in packages::CATALOG {
            let f = terrain::file(data, p.code);
            let dropped = !selected.iter().any(|s| s.code == p.code) || (!m.terrain && only.is_none());
            if f.exists() && dropped {
                std::fs::remove_file(&f)?;
                info!("mappe: tolto il terreno di {}", p.code);
            }
        }
    }
    // Indirizzi con civico (maps.addresses): estratti OSM di Geofabrik.
    if want("indirizzi") && (only.is_some() || m.addresses) {
        for p in &selected {
            if refresh || !addresses::file(data, p.code).exists() {
                addresses::import(data, p).await?;
            }
        }
    }
    if want("tile") || want("indirizzi") {
        for p in packages::CATALOG {
            let f = addresses::file(data, p.code);
            let dropped = !selected.iter().any(|s| s.code == p.code) || (!m.addresses && only.is_none());
            if f.exists() && dropped {
                std::fs::remove_file(&f)?;
                info!("mappe: tolti gli indirizzi di {}", p.code);
            }
        }
    }
    if want("luoghi") {
        let files: Vec<String> = packages::countries(&selected).into_iter().map(String::from).collect();
        let n = places::import(&d, &files).await?;
        info!("mappe: {n} luoghi GeoNames ({})", files.join(", "));
    }
    Ok(())
}
