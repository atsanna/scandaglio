//! Lettura per il server web: tile dagli archivi dei pacchetti scaricati
//! (tiles/world.db e tiles/<PAESE>.db) e luoghi da places.db, con le connessioni
//! tenute aperte e riaperte quando un file cambia (nuovo scaricamento).

use super::packages::{self, Package};
use super::places::{self, Place};
use anyhow::Result;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

static CONNS: Mutex<Option<HashMap<PathBuf, (SystemTime, Connection)>>> = Mutex::new(None);

/// Esegue `f` sulla connessione (sola lettura) al file; None se il file manca.
fn with<T>(path: &Path, f: impl FnOnce(&Connection) -> Result<T>) -> Result<Option<T>> {
    let Ok(mtime) = std::fs::metadata(path).and_then(|m| m.modified()) else {
        return Ok(None);
    };
    let mut g = CONNS.lock().unwrap_or_else(|e| e.into_inner());
    let map = g.get_or_insert_with(HashMap::new);
    if map.get(path).is_none_or(|(t, _)| *t != mtime) {
        let c = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        map.insert(path.to_path_buf(), (mtime, c));
    }
    f(&map[path].1).map(Some)
}

/// La tile x,y allo zoom z tocca il riquadro del pacchetto?
fn covers(p: &Package, z: u8, x: u32, y: u32) -> bool {
    let n = f64::from(1u32 << z);
    let lon = |x: f64| x / n * 360.0 - 180.0;
    let lat = |y: f64| (std::f64::consts::PI * (1.0 - 2.0 * y / n)).sinh().atan().to_degrees();
    let (w, e, nn, s) = (lon(f64::from(x)), lon(f64::from(x + 1)), lat(f64::from(y)), lat(f64::from(y + 1)));
    w <= p.bbox[2] && e >= p.bbox[0] && s <= p.bbox[3] && nn >= p.bbox[1]
}

fn read_tile(path: &Path, z: u8, x: u32, y: u32) -> Result<Option<(Vec<u8>, bool)>> {
    Ok(with(path, |c| {
        let gz: Option<String> = c.query_row("SELECT value FROM meta WHERE key = 'tile_compression'", [], |r| r.get(0)).optional()?;
        let blob: Option<Vec<u8>> = c
            .prepare_cached("SELECT data FROM tiles JOIN contents ON contents.id = tiles.content WHERE z = ?1 AND x = ?2 AND y = ?3")?
            .query_row(rusqlite::params![z, x, y], |r| r.get(0))
            .optional()?;
        Ok(blob.map(|b| (b, gz.as_deref() == Some("2"))))
    })?
    .flatten())
}

/// Una tile: (dati, compressa con gzip). Prima i pacchetti che la toccano, poi il mondo.
pub fn tile(data: &Path, z: u8, x: u32, y: u32) -> Result<Option<(Vec<u8>, bool)>> {
    for p in packages::downloaded(data).into_iter().filter(|p| covers(p, z, x, y)) {
        if let Some(t) = read_tile(&packages::file(data, p.code), z, x, y)? {
            return Ok(Some(t));
        }
    }
    read_tile(&packages::file(data, packages::WORLD), z, x, y)
}

/// Una tile satellitare (WEBP) dai pacchetti che la toccano. MBTiles numera le
/// righe dal basso (schema TMS).
pub fn sat_tile(data: &Path, z: u8, x: u32, y: u32) -> Result<Option<Vec<u8>>> {
    let row = (1u32 << z) - 1 - y;
    for p in packages::downloaded(data).into_iter().filter(|p| covers(p, z, x, y)) {
        let t = with(&super::satellite::file(data, p.code), |c| {
            Ok(c.prepare_cached("SELECT tile_data FROM tiles WHERE zoom_level = ?1 AND tile_column = ?2 AND tile_row = ?3")?
                .query_row(rusqlite::params![z, x, row], |r| r.get::<_, Vec<u8>>(0))
                .optional()?)
        })?
        .flatten();
        if t.is_some() {
            return Ok(t);
        }
    }
    Ok(None)
}

/// Una tile di elevazione (PNG Terrarium) dai pacchetti che la toccano.
pub fn dem_tile(data: &Path, z: u8, x: u32, y: u32) -> Result<Option<Vec<u8>>> {
    let row = (1u32 << z) - 1 - y;
    for p in packages::downloaded(data).into_iter().filter(|p| covers(p, z, x, y)) {
        let t = with(&super::terrain::file(data, p.code), |c| {
            Ok(c.prepare_cached("SELECT tile_data FROM tiles WHERE zoom_level = ?1 AND tile_column = ?2 AND tile_row = ?3")?
                .query_row(rusqlite::params![z, x, row], |r| r.get::<_, Vec<u8>>(0))
                .optional()?)
        })?
        .flatten();
        if t.is_some() {
            return Ok(t);
        }
    }
    Ok(None)
}

/// Zoom massimo del terreno scaricato (None se non c'è).
pub fn dem_info(data: &Path) -> Option<u8> {
    packages::downloaded(data)
        .iter()
        .filter_map(|p| with(&super::terrain::file(data, p.code), |c| Ok(c.query_row("SELECT value FROM metadata WHERE name = 'maxzoom'", [], |r| r.get::<_, String>(0)).optional()?)).ok().flatten().flatten())
        .filter_map(|v| v.parse().ok())
        .max()
}

/// Zoom minimo e massimo delle immagini satellitari scaricate (None se non ce ne
/// sono). Un archivio parziale (solo lo zoom 14, mentre la conversione finisce)
/// ha il minimo alto: sotto non si vede.
pub fn sat_info(data: &Path) -> Option<(u8, u8)> {
    let meta = |p: &Package, k: &str| -> Option<u8> {
        with(&super::satellite::file(data, p.code), |c| Ok(c.query_row("SELECT value FROM metadata WHERE name = ?1", [k], |r| r.get::<_, String>(0)).optional()?))
            .ok()
            .flatten()
            .flatten()
            .and_then(|v| v.parse().ok())
    };
    let list = packages::downloaded(data);
    let max = list.iter().filter_map(|p| meta(p, "maxzoom")).max()?;
    let min = list.iter().filter_map(|p| meta(p, "minzoom")).min().unwrap_or(0);
    Some((min, max))
}

/// Zoom massimo e riquadro dei pacchetti scaricati, per lo stile della mappa.
pub fn info(data: &Path) -> Option<(u8, [f64; 4])> {
    let list = packages::downloaded(data);
    let bounds = packages::bounds(&list)?;
    let max = list
        .iter()
        .filter_map(|p| with(&packages::file(data, p.code), |c| Ok(c.query_row("SELECT value FROM meta WHERE key = 'max_zoom'", [], |r| r.get::<_, String>(0)).optional()?)).ok().flatten().flatten())
        .filter_map(|v| v.parse().ok())
        .max()?;
    Some((max, bounds))
}

/// Indirizzi con civico dei pacchetti scaricati che li hanno. Se la ricerca
/// intera non trova niente (molti indirizzi OSM non hanno la città), le ultime
/// una o due parole si provano come città di GeoNames e la via si cerca intorno.
pub fn search_addresses(data: &Path, q: &str, limit: usize) -> Result<Vec<Place>> {
    let list = packages::downloaded(data);
    let run = |q: &str, near: Option<(f64, f64)>| -> Result<Vec<Place>> {
        let mut out = Vec::new();
        for p in &list {
            if let Some(mut v) = with(&super::addresses::file(data, p.code), |c| super::addresses::search(c, q, p.code, limit, near))? {
                out.append(&mut v);
            }
        }
        out.truncate(limit);
        Ok(out)
    };
    let found = run(q, None)?;
    if !found.is_empty() {
        return Ok(found);
    }
    for n in [1, 2] {
        let Some((street, city)) = super::addresses::without_last_words(q, n) else { continue };
        // La città scritta in qualsiasi lingua (Roma, Rome): basta che la ricerca dei luoghi la trovi.
        let towns = search(data, &city, "", "", 5)?;
        let town = towns.into_iter().find(|t| matches!(t.kind.chars().next(), Some('P' | 'A')));
        if let Some(t) = town {
            let near = run(&street, Some((t.lat, t.lon)))?;
            if !near.is_empty() {
                return Ok(near);
            }
        }
    }
    Ok(vec![])
}

/// Il comune di un punto (per la ricerca sul web di un punto di interesse).
pub fn nearest_town(data: &Path, lat: f64, lon: f64, lang: &str) -> Result<Option<String>> {
    let path = super::dir(data).join("places.db");
    Ok(with(&path, |c| places::nearest_town(c, lat, lon, lang))?.flatten())
}

/// Punti di interesse dei pacchetti scaricati («distributore esso la caletta»):
/// tutte le parole insieme, o le ultime una o due come località e il resto intorno.
pub fn search_pois(data: &Path, q: &str, limit: usize) -> Result<Vec<Place>> {
    let list = packages::downloaded(data);
    let run = |q: &str, near: Option<(f64, f64)>| -> Result<Vec<Place>> {
        let mut out = Vec::new();
        for p in &list {
            if let Some(mut v) = with(&super::addresses::file(data, p.code), |c| super::pois::search(c, q, limit, near))? {
                out.append(&mut v);
            }
        }
        out.truncate(limit);
        Ok(out)
    };
    let found = run(q, None)?;
    if !found.is_empty() {
        return Ok(found);
    }
    for n in [1, 2] {
        let Some((what, town)) = super::addresses::without_last_words(q, n) else { continue };
        if let Some(t) = search(data, &town, "", "", 5)?.into_iter().find(|t| matches!(t.kind.chars().next(), Some('P' | 'A'))) {
            let near = run(&what, Some((t.lat, t.lon)))?;
            if !near.is_empty() {
                return Ok(near);
            }
        }
    }
    Ok(vec![])
}

/// Luoghi dei soli paesi dei pacchetti scaricati.
pub fn search(data: &Path, q: &str, country: &str, lang: &str, limit: usize) -> Result<Vec<Place>> {
    let allowed = packages::countries(&packages::downloaded(data));
    if allowed.is_empty() {
        return Ok(vec![]);
    }
    let path = super::dir(data).join("places.db");
    Ok(with(&path, |c| places::search(c, q, country, lang, &allowed, limit))?.unwrap_or_default())
}
