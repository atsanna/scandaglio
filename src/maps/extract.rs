//! Estrazione di un'area da un archivio PMTiles remoto (il planet di Protomaps,
//! circa 140 GB) senza scaricarlo: si leggono intestazione e directory e poi,
//! con richieste a intervalli, solo i byte delle tile che servono. Le tile
//! finiscono in data/mappe/tiles.db (SQLite), che il server pubblico serve.

use super::pmtiles::{self, Entry, Header};
use anyhow::{bail, Context, Result};
use futures_util::StreamExt;
use rusqlite::{params, Connection};
use std::path::Path;
use tracing::info;

/// Area geografica in gradi: ovest, sud, est, nord.
#[derive(Clone, Copy, Debug)]
pub struct Area {
    pub west: f64,
    pub south: f64,
    pub east: f64,
    pub north: f64,
}

impl Area {
    /// "6.6,35.4,18.6,47.1" (ovest, sud, est, nord).
    pub fn parse(s: &str) -> Result<Area> {
        let v: Vec<f64> = s.split(',').map(|x| x.trim().parse()).collect::<Result<_, _>>().context("area: quattro numeri ovest,sud,est,nord")?;
        anyhow::ensure!(v.len() == 4 && v[0] < v[2] && v[1] < v[3], "area: quattro numeri ovest,sud,est,nord");
        Ok(Area { west: v[0], south: v[1], east: v[2], north: v[3] })
    }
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

/// Tile da prendere: tutto il mondo fino a `world_max`, poi l'area fino a `max_zoom`. In ordine.
pub fn target_ids(area: Area, world_max: u8, max_zoom: u8) -> Vec<u64> {
    let mut ids = Vec::new();
    for z in 0..=max_zoom {
        let n = 1u32 << z;
        let (x0, x1, y0, y1) = if z <= world_max { (0, n - 1, 0, n - 1) } else { (lon_x(area.west, z), lon_x(area.east, z), lat_y(area.north, z), lat_y(area.south, z)) };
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
                anyhow::ensure!(b.len() as u64 == len, "risposta incompleta ({} di {len} byte)", b.len());
                return Ok(b.to_vec());
            }
            Ok(r) if tries >= 3 => bail!("richiesta a intervallo rifiutata: {}", r.status()),
            Err(e) if tries >= 3 => return Err(e.into()),
            _ => {}
        }
        tries += 1;
        tokio::time::sleep(std::time::Duration::from_secs(2 * tries)).await;
    }
}

/// Raccoglie le voci delle tile volute, scendendo nelle directory foglia che le contengono.
async fn resolve(client: &reqwest::Client, url: &str, h: &Header, dir: Vec<Entry>, end: u64, targets: &[u64], out: &mut Vec<(u64, u64, u32)>) -> Result<()> {
    let mut stack = vec![(dir, end)];
    let mut leaves = 0usize;
    while let Some((dir, end)) = stack.pop() {
        for (i, e) in dir.iter().enumerate() {
            let next = dir.get(i + 1).map_or(end, |n| n.tile_id);
            let lo = targets.partition_point(|&t| t < e.tile_id);
            if e.run_length == 0 {
                // Directory foglia: serve solo se contiene qualche tile voluta.
                if lo < targets.len() && targets[lo] < next {
                    let raw = range(client, url, h.leaf_offset + e.offset, e.length as u64).await?;
                    stack.push((pmtiles::parse_directory(&pmtiles::decompress(&raw, h.internal_compression)?)?, next));
                    leaves += 1;
                    if leaves % 50 == 0 {
                        info!("mappe: lette {leaves} directory, {} tile trovate finora", out.len());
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

/// Estrae l'area in `dest` (SQLite). Restituisce (tile, byte scaricati).
pub async fn extract(url: &str, dest: &Path, area: Area, world_max: u8, max_zoom: u8) -> Result<(usize, u64)> {
    let client = reqwest::Client::builder().user_agent(crate::crawl::user_agent()).timeout(std::time::Duration::from_secs(300)).build()?;
    let head = range(&client, url, 0, 16_384).await?;
    let h = pmtiles::parse_header(&head)?;
    let max_zoom = max_zoom.min(h.max_zoom);
    let root_raw = &head[h.root_offset as usize..(h.root_offset + h.root_length) as usize];
    let root = pmtiles::parse_directory(&pmtiles::decompress(root_raw, h.internal_compression)?)?;
    let meta = pmtiles::decompress(&range(&client, url, h.metadata_offset, h.metadata_length).await?, h.internal_compression)?;
    let targets = target_ids(area, world_max, max_zoom);
    info!("mappe: {} tile da cercare (mondo fino a z{world_max}, area fino a z{max_zoom})", targets.len());
    let mut found = Vec::new();
    resolve(&client, url, &h, root, u64::MAX, &targets, &mut found).await?;
    info!("mappe: {} tile presenti nell'archivio", found.len());

    // Contenuti distinti (più tile possono condividere gli stessi byte, come il mare aperto).
    let mut contents: Vec<(u64, u32)> = found.iter().map(|(_, o, l)| (*o, *l)).collect();
    contents.sort_unstable();
    contents.dedup();
    // Blocchi da scaricare: contenuti vicini uniti, fino a 8 MB per richiesta.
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
        ("area", format!("{},{},{},{}", area.west, area.south, area.east, area.north)),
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
            info!("mappe: scaricati {done}/{total_chunks} blocchi, {} MB", bytes_total >> 20);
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
    fn tile_dell_area() {
        let a = Area::parse("8.0,40.5,9.9,41.3").unwrap();
        // Il mondo fino a z2 (1+4+16 tile) più l'area alle zoom 3..=4.
        let ids = target_ids(a, 2, 4);
        assert!(ids.len() > 21 && ids.windows(2).all(|w| w[0] < w[1]));
        assert_eq!(lon_x(0.0, 1), 1);
        assert_eq!(lat_y(0.0, 1), 1);
    }
}
