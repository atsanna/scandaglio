// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Map update notice: once a day the admin compares the local copies with the
//! sources (Protomaps planet builds, Geofabrik extracts for the addresses,
//! GeoNames files, AGEA orthophoto flights) and writes the result to
//! data/mappe/aggiornamenti.json, read by the Overview page.
//! Sources that change every day count only if our copy is older than
//! maps.update_days days; WorldCover (2021) and the terrain do not change.

use super::packages;
use anyhow::Result;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const AGEA_SERVICES: &str = "https://geoportale.agea.gov.it/image/rest/services/AgEA?f=json";
/// Latest AGEA flight in the prepared orthophotos (tools/ortofoto.py, MindEarth copy 2022–2024).
const AGEA_LAST_YEAR: u32 = 2024;

/// A source newer than our copy.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Update {
    /// tiles, addresses, places, ortho
    pub kind: String,
    /// Package (IT, FR…), or empty if it concerns everything.
    pub package: String,
    /// Date of our copy and of the source (seconds), or years for the orthophotos.
    pub local: i64,
    pub remote: i64,
}

#[derive(Serialize, Deserialize, Default, Debug)]
pub struct Report {
    pub checked_at: i64,
    pub items: Vec<Update>,
    /// Sources that did not respond (the check is retried the next day).
    pub errors: Vec<String>,
}

pub fn file(data: &Path) -> PathBuf {
    super::dir(data).join("aggiornamenti.json")
}

pub fn load(data: &Path) -> Option<Report> {
    serde_json::from_str(&std::fs::read_to_string(file(data)).ok()?).ok()
}

fn now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

fn mtime(path: &Path) -> Option<i64> {
    let t = std::fs::metadata(path).and_then(|m| m.modified()).ok()?;
    Some(t.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64)
}

/// Date of a planet build from its URL (…/20261205.pmtiles).
fn build_date(url: &str) -> Option<i64> {
    let key = url.rsplit('/').next()?.split('.').next()?;
    let d = chrono::NaiveDate::parse_from_str(key, "%Y%m%d").ok()?;
    Some(d.and_hms_opt(0, 0, 0)?.and_utc().timestamp())
}

/// Planet build a tile archive comes from ("source" meta key).
fn local_build(path: &Path) -> Option<i64> {
    let c = rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()?;
    let src: String = c.query_row("SELECT value FROM meta WHERE key = 'source'", [], |r| r.get(0)).ok()?;
    build_date(&src)
}

/// Date of a remote file (Last-Modified), via a HEAD request.
async fn last_modified(client: &reqwest::Client, url: &str) -> Result<i64> {
    let r = client.head(url).send().await?.error_for_status()?;
    let v = r.headers().get(reqwest::header::LAST_MODIFIED).and_then(|v| v.to_str().ok()).ok_or_else(|| anyhow::anyhow!("no date"))?;
    Ok(chrono::DateTime::parse_from_rfc2822(v)?.timestamp())
}

/// The comparison with the sources. `days`: minimum age of our copy for a newer
/// source to count (builds and extracts come out every day).
pub async fn check(data: &Path, days: u32) -> Report {
    let mut rep = Report { checked_at: now(), ..Default::default() };
    let client = match reqwest::Client::builder().user_agent(crate::crawl::user_agent()).timeout(Duration::from_secs(60)).build() {
        Ok(c) => c,
        Err(e) => {
            rep.errors.push(e.to_string());
            return rep;
        }
    };
    let gap = i64::from(days) * 86_400;
    let newer = |local: i64, remote: i64| remote - local >= gap;
    let list = packages::downloaded(data);

    // Vector tiles: the latest planet build against the packages' one.
    match super::latest_planet().await {
        Ok(url) => {
            if let Some(remote) = build_date(&url) {
                for p in &list {
                    if let Some(local) = local_build(&packages::file(data, p.code)).filter(|l| newer(*l, remote)) {
                        rep.items.push(Update { kind: "tiles".into(), package: p.code.into(), local, remote });
                    }
                }
            }
        }
        Err(e) => rep.errors.push(format!("Protomaps: {e}")),
    }
    for p in &list {
        // Addresses and points of interest: the Geofabrik extract.
        if let Some(local) = mtime(&super::addresses::file(data, p.code)) {
            match last_modified(&client, &super::addresses::source_url(p)).await {
                Ok(remote) if newer(local, remote) => rep.items.push(Update { kind: "addresses".into(), package: p.code.into(), local, remote }),
                Ok(_) => {}
                Err(e) => rep.errors.push(format!("Geofabrik {}: {e}", p.code)),
            }
        }
    }
    // Places: the GeoNames files of the downloaded countries.
    if let Some(local) = mtime(&super::dir(data).join("places.db")) {
        let mut remote = None::<i64>;
        for p in &list {
            for f in p.geonames {
                match last_modified(&client, &super::places::source_url(f)).await {
                    Ok(t) => remote = Some(remote.map_or(t, |r| r.max(t))),
                    Err(e) => rep.errors.push(format!("GeoNames {f}: {e}")),
                }
            }
        }
        if let Some(remote) = remote.filter(|r| newer(local, *r)) {
            rep.items.push(Update { kind: "places".into(), package: String::new(), local, remote });
        }
    }
    // Orthophotos: an AGEA flight newer than the prepared ones.
    if list.iter().any(|p| super::ortho::file(data, p.code).exists()) {
        match agea_years(&client).await {
            Ok(years) => {
                if let Some(y) = years.into_iter().filter(|y| *y > AGEA_LAST_YEAR).max() {
                    rep.items.push(Update { kind: "ortho".into(), package: String::new(), local: i64::from(AGEA_LAST_YEAR), remote: i64::from(y) });
                }
            }
            Err(e) => rep.errors.push(format!("AGEA: {e}")),
        }
    }
    rep
}

/// Years of the flights published by AGEA ("Ortofoto_AgEA_<year>" services).
async fn agea_years(client: &reqwest::Client) -> Result<Vec<u32>> {
    let v: serde_json::Value = client.get(AGEA_SERVICES).send().await?.error_for_status()?.json().await?;
    Ok(v["services"]
        .as_array()
        .map(|a| a.iter().filter_map(|s| s["name"].as_str()?.rsplit('_').next()?.parse().ok()).collect())
        .unwrap_or_default())
}

/// Checks whether the last result is more than a day old (or missing) and, if so, redoes it.
pub async fn refresh_if_old(data: &Path) {
    let cfg = crate::config::current();
    if !cfg.maps.enabled || !cfg.maps.update_check || packages::downloaded(data).is_empty() {
        return;
    }
    if load(data).is_some_and(|r| now() - r.checked_at < 86_400) {
        return;
    }
    let rep = check(data, cfg.maps.update_days).await;
    tracing::info!("maps: update check, {} to update, {} sources without a response", rep.items.len(), rep.errors.len());
    if let Ok(s) = serde_json::to_string_pretty(&rep) {
        let _ = std::fs::write(file(data), s);
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn build_date_from_url() {
        assert_eq!(super::build_date("https://build.protomaps.com/20261205.pmtiles"), Some(1_796_428_800));
        assert_eq!(super::build_date("https://esempio.it/planet.pmtiles"), None);
    }
}
