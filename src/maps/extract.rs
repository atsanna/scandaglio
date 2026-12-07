// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Extraction of an area from a remote PMTiles archive (the Protomaps planet,
//! about 140 GB) without downloading it: the header and directories are read and
//! then, with range requests, only the bytes of the needed tiles. The tiles end
//! up in data/mappe/tiles.db (SQLite), which the public server serves.

use super::pmtiles::{self, Entry, Header};
use anyhow::{bail, Result};
use futures_util::StreamExt;
use rusqlite::{params, Connection};
use std::path::Path;
use tracing::info;

/// Geographic area in degrees: west, south, east, north.
#[derive(Clone, Copy, Debug)]
pub struct Area {
    pub west: f64,
    pub south: f64,
    pub east: f64,
    pub north: f64,
}


fn lon_x(lon: f64, z: u8) -> u32 {
    let n = (1u64 << z) as f64;
    (((lon + 180.0) / 360.0 * n).floor().clamp(0.0, n - 1.0)) as u32
}

fn lat_y(lat: f64, z: u8) -> u32 {
    let n = (1u64 << z) as f64;
    let r = lat.clamp(-85.0511, 85.0511).to_radians();
    ((1.0 - (r.tan() + 1.0 / r.cos()).ln() / std::f64::consts::PI) / 2.0 * n).floor().clamp(0.0, n - 1.0) as u32
}

/// Tiles to look up: the whole world up to `world_max` (if given), then the area
/// (if given) up to `max_zoom`.
pub fn target_ids(area: Option<Area>, world_max: Option<u8>, max_zoom: u8) -> Vec<u64> {
    let mut ids = Vec::new();
    for z in 0..=max_zoom {
        let n = 1u32 << z;
        let (x0, x1, y0, y1) = match area {
            _ if world_max.is_some_and(|w| z <= w) => (0, n - 1, 0, n - 1),
            Some(a) => (lon_x(a.west, z), lon_x(a.east, z), lat_y(a.north, z), lat_y(a.south, z)),
            None => continue,
        };
        for x in x0..=x1 {
            for y in y0..=y1 {
                ids.push(pmtiles::zxy_to_id(z, x, y));
            }
        }
    }
    ids.sort_unstable();
    ids
}

async fn range(client: &reqwest::Client, url: &str, offset: u64, len: u64) -> Result<Vec<u8>> {
    let mut tries = 0;
    loop {
        let res = client.get(url).header("Range", format!("bytes={}-{}", offset, offset + len - 1)).send().await;
        match res {
            Ok(r) if r.status() == reqwest::StatusCode::PARTIAL_CONTENT => {
                let b = r.bytes().await?;
                anyhow::ensure!(b.len() as u64 == len, "incomplete response ({} of {len} bytes)", b.len());
                return Ok(b.to_vec());
            }
            Ok(r) if tries >= 3 => bail!("range request refused: {}", r.status()),
            Err(e) if tries >= 3 => return Err(e.into()),
            _ => {}
        }
        tries += 1;
        tokio::time::sleep(std::time::Duration::from_secs(2 * tries)).await;
    }
}

/// Collects the entries of the wanted tiles, descending into the leaf directories that contain them.
async fn resolve(client: &reqwest::Client, url: &str, h: &Header, dir: Vec<Entry>, end: u64, targets: &[u64], out: &mut Vec<(u64, u64, u32)>) -> Result<()> {
    let mut stack = vec![(dir, end)];
    let mut leaves = 0usize;
    while let Some((dir, end)) = stack.pop() {
        for (i, e) in dir.iter().enumerate() {
            let next = dir.get(i + 1).map_or(end, |n| n.tile_id);
            let lo = targets.partition_point(|&t| t < e.tile_id);
            if e.run_length == 0 {
                // Leaf directory: needed only if it contains some wanted tile.
                if lo < targets.len() && targets[lo] < next {
                    let raw = range(client, url, h.leaf_offset + e.offset, e.length as u64).await?;
                    stack.push((pmtiles::parse_directory(&pmtiles::decompress(&raw, h.internal_compression)?)?, next));
                    leaves += 1;
                    if leaves % 50 == 0 {
                        info!("maps: read {leaves} directories, {} tiles found so far", out.len());
                    }
                }
            } else {
                let stop = e.tile_id + e.run_length as u64;
                for &t in &targets[lo..targets.partition_point(|&t| t < stop)] {
                    out.push((t, e.offset, e.length));
                }
            }
        }
    }
    Ok(())
}

/// Extracts the area into `dest` (SQLite). Returns (tiles, bytes downloaded).
pub async fn extract(url: &str, dest: &Path, area: Option<Area>, world_max: Option<u8>, max_zoom: u8) -> Result<(usize, u64)> {
    let client = reqwest::Client::builder().user_agent(crate::crawl::user_agent()).timeout(std::time::Duration::from_secs(300)).build()?;
    let head = range(&client, url, 0, 16_384).await?;
    let h = pmtiles::parse_header(&head)?;
    let max_zoom = max_zoom.min(h.max_zoom);
    let root_raw = &head[h.root_offset as usize..(h.root_offset + h.root_length) as usize];
    let root = pmtiles::parse_directory(&pmtiles::decompress(root_raw, h.internal_compression)?)?;
    let meta = pmtiles::decompress(&range(&client, url, h.metadata_offset, h.metadata_length).await?, h.internal_compression)?;
    let targets = target_ids(area, world_max, max_zoom);
    info!("maps: {} tiles to look up up to z{max_zoom}", targets.len());
    let mut found = Vec::new();
    resolve(&client, url, &h, root, u64::MAX, &targets, &mut found).await?;
    info!("maps: {} tiles present in the archive", found.len());

    // Distinct contents (several tiles can share the same bytes, like the open sea).
    let mut contents: Vec<(u64, u32)> = found.iter().map(|(_, o, l)| (*o, *l)).collect();
    contents.sort_unstable();
    contents.dedup();
    // Chunks to download: nearby contents merged, up to 8 MB per request.
    let mut chunks: Vec<(u64, u64, Vec<(u64, u32)>)> = Vec::new();
    for (o, l) in contents {
        match chunks.last_mut() {
            Some((start, end, items)) if o <= *end + 32_768 && o + l as u64 - *start <= 8 << 20 => {
                *end = (*end).max(o + l as u64);
                items.push((o, l));
            }
            _ => chunks.push((o, o + l as u64, vec![(o, l)])),
        }
    }
    let tmp = dest.with_extension("db.part");
    let _ = std::fs::remove_file(&tmp);
    let mut db = Connection::open(&tmp)?;
    db.execute_batch(
        "PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;
         CREATE TABLE meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);
         CREATE TABLE contents(id INTEGER PRIMARY KEY, data BLOB NOT NULL);
         CREATE TABLE tiles(z INTEGER NOT NULL, x INTEGER NOT NULL, y INTEGER NOT NULL, content INTEGER NOT NULL, PRIMARY KEY (z, x, y)) WITHOUT ROWID;",
    )?;
    for (k, v) in [
        ("tile_compression", h.tile_compression.to_string()),
        ("tile_type", h.tile_type.to_string()),
        ("max_zoom", max_zoom.to_string()),
        ("source", url.to_string()),
        ("area", area.map(|a| format!("{},{},{},{}", a.west, a.south, a.east, a.north)).unwrap_or_default()),
        ("metadata", String::from_utf8_lossy(&meta).into_owned()),
        ("built_at", chrono::Utc::now().timestamp().to_string()),
    ] {
        db.execute("INSERT INTO meta(key, value) VALUES (?1, ?2)", params![k, v])?;
    }
    let total_chunks = chunks.len();
    let base = h.tile_data_offset;
    let mut stream = futures_util::stream::iter(chunks.into_iter().map(|(start, end, items)| {
        let client = client.clone();
        async move { range(&client, url, base + start, end - start).await.map(|bytes| (start, items, bytes)) }
    }))
    .buffer_unordered(6);
    let (mut done, mut bytes_total) = (0usize, 0u64);
    while let Some(res) = stream.next().await {
        let (start, items, bytes) = res?;
        bytes_total += bytes.len() as u64;
        let tx = db.transaction()?;
        for (o, l) in items {
            let s = (o - start) as usize;
            tx.execute("INSERT OR IGNORE INTO contents(id, data) VALUES (?1, ?2)", params![o as i64, &bytes[s..s + l as usize]])?;
        }
        tx.commit()?;
        done += 1;
        if done % 20 == 0 || done == total_chunks {
            info!("maps: downloaded {done}/{total_chunks} chunks, {} MB", bytes_total >> 20);
        }
    }
    let tx = db.transaction()?;
    for (id, o, _) in &found {
        let (z, x, y) = pmtiles::id_to_zxy(*id);
        tx.execute("INSERT INTO tiles(z, x, y, content) VALUES (?1, ?2, ?3, ?4)", params![z, x, y, *o as i64])?;
    }
    tx.commit()?;
    drop(db);
    std::fs::rename(&tmp, dest)?;
    Ok((found.len(), bytes_total))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tiles_of_the_area() {
        let a = Area { west: 8.0, south: 40.5, east: 9.9, north: 41.3 };
        // The world up to z2 (1+4+16 tiles) plus the area at zooms 3..=4.
        let ids = target_ids(Some(a), Some(2), 4);
        assert!(ids.len() > 21 && ids.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(lon_x(0.0, 1), 1);
        assert_eq!(lat_y(0.0, 1), 1);
    }
}
