// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Local maps: OpenStreetMap vector tiles extracted from the Protomaps planet
//! (ODbL), places from GeoNames (CC BY 4.0), MapLibre GL JS and fonts, all in
//! data/mappe/ and served by our own server (no external resources).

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

/// URL of the latest planet build in the Protomaps v4 schema.
pub(crate) async fn latest_planet() -> Result<String> {
    let client = reqwest::Client::builder().user_agent(crate::crawl::user_agent()).build()?;
    let builds: serde_json::Value = client.get(BUILDS).send().await?.error_for_status()?.json().await?;
    let key = builds
        .as_array()
        .context("invalid build list")?
        .iter()
        .rev()
        .find(|b| b["version"].as_str().is_some_and(|v| v.starts_with('4')))
        .and_then(|b| b["key"].as_str())
        .context("no v4 build in the list")?
        .to_string();
    Ok(format!("https://build.protomaps.com/{key}"))
}

/// Downloads what is missing from the selected packages (maps.packages), removes
/// those no longer selected, rebuilds the places. `only`: "tile", "luoghi" or
/// "file"; `refresh` also downloads again the packages already present (update
/// to the latest build).
pub async fn download(data: &Path, only: Option<&str>, refresh: bool) -> Result<()> {
    let cfg = crate::config::current();
    let m = &cfg.maps;
    let d = dir(data);
    std::fs::create_dir_all(packages::tiles_dir(data))?;
    let selected: Vec<&packages::Package> = m.packages.iter().filter_map(|c| packages::find(c)).collect();
    for c in m.packages.iter().filter(|c| packages::find(c).is_none()) {
        tracing::warn!("maps: unknown package {c}");
    }
    let want = |p: &str| only.is_none_or(|o| o == p);
    if want("file") {
        assets::download(&d).await?;
    }
    if want("tile") {
        // Single archive of the early versions: it becomes the Italy package.
        let legacy = d.join("tiles.db");
        if legacy.exists() && !packages::file(data, "IT").exists() {
            std::fs::rename(&legacy, packages::file(data, "IT"))?;
            info!("maps: tiles.db becomes the IT package");
        }
        let mut url = m.planet.trim().to_string();
        let world = packages::file(data, packages::WORLD);
        let todo: Vec<&&packages::Package> = selected.iter().filter(|p| refresh || !packages::file(data, p.code).exists()).collect();
        if (refresh || !world.exists() || !todo.is_empty()) && url.is_empty() {
            url = latest_planet().await?;
        }
        if refresh || !world.exists() {
            info!("maps: world up to z{} from {url}", m.world_max_zoom);
            let (n, bytes) = extract::extract(&url, &world, None, Some(m.world_max_zoom), m.world_max_zoom).await?;
            info!("maps: world, {n} tiles, {} MB", bytes >> 20);
        }
        for p in todo {
            info!("maps: package {} up to z{} from {url}", p.code, m.max_zoom);
            let (n, bytes) = extract::extract(&url, &packages::file(data, p.code), Some(p.area()), None, m.max_zoom).await?;
            info!("maps: package {}, {n} tiles, {} MB", p.code, bytes >> 20);
        }
        for p in packages::downloaded(data) {
            if !selected.iter().any(|s| s.code == p.code) {
                std::fs::remove_file(packages::file(data, p.code))?;
                info!("maps: removed package {}", p.code);
            }
        }
    }
    // Satellite imagery (maps.satellite): only on request, it is the longest step.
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
                info!("maps: removed the satellite imagery of {}", p.code);
            }
        }
    }
    // Terrain for the 3D view (maps.terrain).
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
                info!("maps: removed the terrain of {}", p.code);
            }
        }
    }
    // Addresses with house numbers (maps.addresses): Geofabrik OSM extracts.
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
                info!("maps: removed the addresses of {}", p.code);
            }
        }
    }
    if want("luoghi") {
        let files: Vec<String> = packages::countries(&selected).into_iter().map(String::from).collect();
        let n = places::import(&d, &files).await?;
        info!("maps: {n} GeoNames places ({})", files.join(", "));
    }
    Ok(())
}
