// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Modello del terreno per la vista 3D: le tile di elevazione «Terrain Tiles»
//! (Mapzen/Tilezen, AWS Open Data, formato Terrarium) del riquadro di ogni
//! pacchetto, fino a maps.terrain_max_zoom, in tiles/dem-<PAESE>.mbtiles.
//! Fonti: EU-DEM (Copernicus), SRTM e GMTED2010 (USGS), ETOPO1 (NOAA).

use super::packages::Package;
use anyhow::Result;
use futures_util::StreamExt;
use std::path::{Path, PathBuf};
use tracing::info;

const TILES: &str = "https://s3.amazonaws.com/elevation-tiles-prod/terrarium";
pub const ATTRIBUTION: &str = "Terreno: Produced using Copernicus data and information funded by the European Union - EU-DEM layers; SRTM e GMTED2010 courtesy of the U.S. Geological Survey; ETOPO1 U.S. National Oceanic and Atmospheric Administration";

pub fn file(data: &Path, code: &str) -> PathBuf {
    super::packages::tiles_dir(data).join(format!("dem-{code}.mbtiles"))
}

/// Scarica le tile di elevazione del pacchetto (8 alla volta) in un MBTiles.
pub async fn build(data: &Path, p: &Package, max_zoom: u8) -> Result<usize> {
    let client = super::fetch::client()?;
    let ids = super::extract::target_ids(Some(p.area()), None, max_zoom);
    info!("terreno {}: {} tile fino allo zoom {max_zoom}", p.code, ids.len());
    let dest = file(data, p.code);
    let tmp = dest.with_extension("mbtiles.part");
    let _ = std::fs::remove_file(&tmp);
    let mut db = rusqlite::Connection::open(&tmp)?;
    db.execute_batch(
        "PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF;
         CREATE TABLE metadata (name TEXT, value TEXT);
         CREATE TABLE tiles (zoom_level INTEGER, tile_column INTEGER, tile_row INTEGER, tile_data BLOB);",
    )?;
    let fetches = ids.into_iter().map(|id| {
        let (z, x, y) = super::pmtiles::id_to_zxy(id);
        let client = client.clone();
        async move {
            let url = format!("{TILES}/{z}/{x}/{y}.png");
            let mut tries = 0;
            loop {
                match client.get(&url).send().await.and_then(|r| r.error_for_status()) {
                    Ok(r) => return (z, x, y, r.bytes().await.ok().map(|b| b.to_vec())),
                    Err(_) if tries < 4 => {
                        tries += 1;
                        tokio::time::sleep(std::time::Duration::from_secs(2 * tries)).await;
                    }
                    Err(_) => return (z, x, y, None),
                }
            }
        }
    });
    let mut stream = futures_util::stream::iter(fetches).buffer_unordered(8);
    let tx = db.transaction()?;
    let mut n = 0usize;
    {
        let mut ins = tx.prepare("INSERT INTO tiles VALUES (?1, ?2, ?3, ?4)")?;
        while let Some((z, x, y, data)) = stream.next().await {
            if let Some(d) = data {
                ins.execute(rusqlite::params![z, x, (1u32 << z) - 1 - y, d])?;
                n += 1;
                if n % 2000 == 0 {
                    info!("terreno {}: {n} tile", p.code);
                }
            }
        }
        let mut meta = tx.prepare("INSERT INTO metadata VALUES (?1, ?2)")?;
        for (k, v) in [("name", "Terrain Tiles"), ("format", "png"), ("encoding", "terrarium"), ("attribution", ATTRIBUTION)] {
            meta.execute([k, v])?;
        }
        meta.execute(rusqlite::params!["maxzoom", max_zoom.to_string()])?;
    }
    tx.commit()?;
    db.execute_batch("CREATE UNIQUE INDEX tile_index ON tiles (zoom_level, tile_column, tile_row);")?;
    drop(db);
    std::fs::rename(&tmp, &dest)?;
    info!("terreno {}: {n} tile, {} MB", p.code, std::fs::metadata(&dest).map(|m| m.len() >> 20).unwrap_or(0));
    Ok(n)
}
