// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Satellite imagery for the packages: the ESA WorldCover 2021 Sentinel-2 mosaic
//! (10 m, CC BY 4.0, "© ESA WorldCover project / Contains modified Copernicus
//! Sentinel data (2021)"): the country's 1°×1° cells are downloaded from the
//! public bucket into a working folder (in parallel, then deleted), GDAL
//! reprojects them on all cores into WEBP tiles at zoom 14 (transparent where
//! there is no data) and computes the lower zooms: tiles/sat-<COUNTRY>.mbtiles.
//! Requires GDAL installed (gdal-bin).

use super::packages::Package;
use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use std::path::{Path, PathBuf};
use tokio::process::Command;
use tracing::info;

const BUCKET: &str = "https://esa-worldcover-s2.s3.eu-central-1.amazonaws.com";
const PREFIX: &str = "rgbnir/2021";
pub const ATTRIBUTION: &str = "© ESA WorldCover project / Contains modified Copernicus Sentinel data (2021)";

const MIN_ZOOM: u8 = 5;
const MAX_ZOOM: u8 = 14;

/// Collects the z/x/y.webp tiles from gdal2tiles into an MBTiles file (TMS rows, counted from the bottom).
fn pack(dir: &Path, out: &Path, bbox: [f64; 4]) -> Result<usize> {
    let _ = std::fs::remove_file(out);
    let mut db = rusqlite::Connection::open(out)?;
    db.execute_batch(
        "PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF;
         CREATE TABLE metadata (name TEXT, value TEXT);
         CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);",
    )?;
    let tx = db.transaction()?;
    let mut n = 0usize;
    {
        let mut ins = tx.prepare("INSERT INTO tiles VALUES (?1, ?2, ?3, ?4)")?;
        for z in MIN_ZOOM..=MAX_ZOOM {
            let Ok(xs) = std::fs::read_dir(dir.join(z.to_string())) else { continue };
            for xe in xs.flatten() {
                let Some(x) = xe.file_name().to_str().and_then(|s| s.parse::<u32>().ok()) else { continue };
                for ye in std::fs::read_dir(xe.path())?.flatten() {
                    let name = ye.file_name();
                    let Some(y) = name.to_str().and_then(|s| s.strip_suffix(".webp")).and_then(|s| s.parse::<u32>().ok()) else { continue };
                    let row = (1u32 << z) - 1 - y;
                    ins.execute(rusqlite::params![z, x, row, std::fs::read(ye.path())?])?;
                    n += 1;
                }
            }
        }
        let mut meta = tx.prepare("INSERT INTO metadata VALUES (?1, ?2)")?;
        let bounds = format!("{},{},{},{}", bbox[0], bbox[1], bbox[2], bbox[3]);
        for (k, v) in [("name", "WorldCover"), ("type", "overlay"), ("version", "1.3"), ("format", "webp"), ("bounds", bounds.as_str()), ("attribution", ATTRIBUTION)] {
            meta.execute([k, v])?;
        }
        meta.execute(rusqlite::params!["minzoom", MIN_ZOOM.to_string()])?;
        meta.execute(rusqlite::params!["maxzoom", MAX_ZOOM.to_string()])?;
    }
    tx.commit()?;
    db.execute_batch("CREATE UNIQUE INDEX tile_index ON tiles (zoom_level, tile_column, tile_row);")?;
    Ok(n)
}

pub fn file(data: &Path, code: &str) -> PathBuf {
    super::packages::tiles_dir(data).join(format!("sat-{code}.mbtiles"))
}

/// Name of the 1°×1° cell whose south-west corner is at (lat, lon): N41E012, S05W070.
fn cell(lat: i32, lon: i32) -> String {
    format!("{}{:02}{}{:03}", if lat >= 0 { 'N' } else { 'S' }, lat.abs(), if lon >= 0 { 'E' } else { 'W' }, lon.abs())
}

/// The bucket files that touch the package's bounding box (sea-only cells do not exist).
async fn cells(client: &reqwest::Client, p: &Package) -> Result<Vec<String>> {
    let [w, s, e, n] = p.bbox;
    let mut out = Vec::new();
    for lat in (s.floor() as i32)..=(n.ceil() as i32 - 1) {
        let band = cell(lat, 0)[..3].to_string();
        let url = format!("{BUCKET}/?list-type=2&prefix={PREFIX}/{band}/&max-keys=1000");
        let xml = client.get(&url).send().await?.error_for_status()?.text().await?;
        for key in xml.split("<Key>").skip(1).filter_map(|k| k.split("</Key>").next()) {
            let wanted = ((w.floor() as i32)..=(e.ceil() as i32 - 1)).any(|lon| key.contains(&format!("_{}_", cell(lat, lon))));
            if wanted && key.ends_with(".tif") {
                out.push(format!("{BUCKET}/{key}"));
            }
        }
    }
    Ok(out)
}

async fn run(args: &[&str]) -> Result<()> {
    let status = Command::new(args[0])
        .args(&args[1..])
        .env("GDAL_HTTP_MAX_RETRY", "8")
        .env("GDAL_HTTP_RETRY_DELAY", "3")
        .env("GDAL_CACHEMAX", "1024")
        .env("GDAL_NUM_THREADS", "ALL_CPUS")
        .env("VSI_CACHE", "TRUE")
        .env("GDAL_DISABLE_READDIR_ON_OPEN", "EMPTY_DIR")
        .status()
        .await
        .with_context(|| format!("{} did not start: GDAL is required (gdal-bin)", args[0]))?;
    if !status.success() {
        bail!("{} exited with an error ({status})", args[0]);
    }
    Ok(())
}

/// Downloads a cell into the working folder (unless it is already there from a previous attempt).
async fn fetch(client: &reqwest::Client, url: &str, dir: &Path) -> Result<PathBuf> {
    let dest = dir.join(url.rsplit('/').next().unwrap_or("cella.tif"));
    if !dest.exists() {
        super::fetch::download(client, url, &dest, "satellite").await?;
    }
    Ok(dest)
}

/// Builds sat-<COUNTRY>.mbtiles; the new file replaces the old one only at the end.
pub async fn build(data: &Path, p: &Package) -> Result<()> {
    let client = super::fetch::client()?;
    let list = cells(&client, p).await?;
    if list.is_empty() {
        bail!("no WorldCover imagery for {}", p.code);
    }
    info!("satellite {}: {} WorldCover cells", p.code, list.len());
    let dest = file(data, p.code);
    let work = dest.with_extension("lavoro");
    std::fs::create_dir_all(&work)?;
    let mut done = 0usize;
    let mut local: Vec<String> = Vec::new();
    let mut downloads = futures_util::stream::iter(list.iter().map(|u| fetch(&client, u, &work))).buffer_unordered(4);
    while let Some(path) = downloads.next().await {
        local.push(path?.to_string_lossy().into_owned());
        done += 1;
        if done % 10 == 0 || done == list.len() {
            info!("satellite {}: downloaded {done}/{} cells", p.code, list.len());
        }
    }
    drop(downloads);
    local.sort();
    let w = |name: &str| work.join(name).to_string_lossy().into_owned();
    let (src, byte, out) = (w("src.vrt"), w("byte.vrt"), w("sat.mbtiles"));
    let _ = std::fs::remove_file(&out);
    let mut args = vec!["gdalbuildvrt", "-q", "-b", "1", "-b", "2", "-b", "3", "-srcnodata", "0", "-vrtnodata", "0", &src];
    args.extend(local.iter().map(String::as_str));
    run(&args).await?;
    // Reflectance 0–0.25 mapped to 1–255 with a little gamma: natural colours; 0 stays "no data".
    run(&["gdal_translate", "-q", "-of", "VRT", "-ot", "Byte", "-scale", "0", "2500", "1", "255", "-exponent", "0.75", "-a_nodata", "0", &src, &byte]).await?;
    // gdal2tiles reprojects and cuts into WEBP tiles with one process per core,
    // writing each tile only once (gdalwarp to MBTiles kept rewriting
    // half-finished tiles, on a single core).
    let dir = w("tile");
    let _ = std::fs::remove_dir_all(&dir);
    let procs = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4).to_string();
    let zooms = format!("{MIN_ZOOM}-{MAX_ZOOM}");
    info!("satellite {}: tiles from zoom {MIN_ZOOM} to {MAX_ZOOM} with {procs} processes", p.code);
    run(&["gdal2tiles", "-q", "--xyz", "-z", &zooms, "--processes", &procs, "-r", "bilinear", "--tiledriver=WEBP", "--webp-quality=75", "-x", "-w", "none", "-a", "0", &byte, &dir]).await?;
    info!("satellite {}: collecting the tiles into an archive", p.code);
    let (d2, o2, b2) = (PathBuf::from(&dir), PathBuf::from(&out), p.bbox);
    let n = tokio::task::spawn_blocking(move || pack(&d2, &o2, b2)).await??;
    info!("satellite {}: {n} tiles", p.code);
    std::fs::remove_dir_all(&dir)?;
    std::fs::rename(&out, &dest)?;
    std::fs::remove_dir_all(&work)?;
    info!("satellite {}: {} MB", p.code, std::fs::metadata(&dest).map(|m| m.len() >> 20).unwrap_or(0));
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn cell_names() {
        assert_eq!(super::cell(41, 12), "N41E012");
        assert_eq!(super::cell(-5, -70), "S05W070");
    }
}
