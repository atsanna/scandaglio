//! Mappe in locale: tile vettoriali OpenStreetMap estratte dal planet di
//! Protomaps (ODbL), luoghi da GeoNames (CC BY 4.0), MapLibre GL JS e font, tutto
//! in data/mappe/ e servito dal nostro server (nessuna risorsa esterna).

pub mod assets;
pub mod extract;
pub mod places;
pub mod pmtiles;
pub mod serve;
pub mod style;

use anyhow::{Context, Result};
use std::path::{Path, PathBuf};
use tracing::info;

pub const DIR: &str = "mappe";
const BUILDS: &str = "https://build-metadata.protomaps.dev/builds.json";

pub fn dir(data: &Path) -> PathBuf {
    data.join(DIR)
}

/// Indirizzo dell'ultima build del planet nello schema v4 di Protomaps.
async fn latest_planet() -> Result<String> {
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

/// Scarica o aggiorna le parti indicate: "tile", "luoghi", "file" (vuoto = tutte).
pub async fn download(data: &Path, only: Option<&str>) -> Result<()> {
    let cfg = crate::config::current();
    let m = &cfg.maps;
    let d = dir(data);
    std::fs::create_dir_all(&d)?;
    let want = |p: &str| only.is_none_or(|o| o == p);
    if want("file") {
        assets::download(&d).await?;
    }
    if want("luoghi") {
        let n = places::import(&d, &m.geonames).await?;
        info!("mappe: {n} luoghi GeoNames");
    }
    if want("tile") {
        let url = if m.planet.trim().is_empty() { latest_planet().await? } else { m.planet.trim().to_string() };
        let area = extract::Area::parse(&m.area)?;
        info!("mappe: estraggo {} da {url}", m.area);
        let (n, bytes) = extract::extract(&url, &d.join("tiles.db"), area, m.world_max_zoom, m.max_zoom).await?;
        info!("mappe: {n} tile, {} MB scaricati", bytes >> 20);
    }
    Ok(())
}
