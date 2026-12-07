// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Reading for the web server: tiles from the archives of the downloaded packages
//! (tiles/world.db and tiles/<COUNTRY>.db) and places from places.db, with the
//! connections kept open and reopened when a file changes (new download).

use super::packages::{self, Package};
use super::places::{self, Place};
use anyhow::Result;
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::SystemTime;

static CONNS: Mutex<Option<HashMap<PathBuf, (SystemTime, Connection)>>> = Mutex::new(None);

/// Runs `f` on the (read-only) connection to the file; None if the file is missing.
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

/// Does tile x,y at zoom z touch the package's bounding box?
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

/// A tile: (data, gzip-compressed). First the packages that touch it, then the world.
pub fn tile(data: &Path, z: u8, x: u32, y: u32) -> Result<Option<(Vec<u8>, bool)>> {
    for p in packages::downloaded(data).into_iter().filter(|p| covers(p, z, x, y)) {
        if let Some(t) = read_tile(&packages::file(data, p.code), z, x, y)? {
            return Ok(Some(t));
        }
    }
    read_tile(&packages::file(data, packages::WORLD), z, x, y)
}

/// A tile from the MBTiles archives of one kind (satellite, terrain, orthophotos)
/// of the packages that touch it. MBTiles numbers rows from the bottom (TMS scheme).
fn package_tile(data: &Path, z: u8, x: u32, y: u32, file: fn(&Path, &str) -> PathBuf) -> Result<Option<Vec<u8>>> {
    let row = (1u32 << z) - 1 - y;
    for p in packages::downloaded(data).into_iter().filter(|p| covers(p, z, x, y)) {
        let t = with(&file(data, p.code), |c| {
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

/// A metadata value of an MBTiles archive (None if the archive or the key is missing).
fn meta(path: &Path, key: &str) -> Option<String> {
    with(path, |c| Ok(c.query_row("SELECT value FROM metadata WHERE name = ?1", [key], |r| r.get::<_, String>(0)).optional()?)).ok().flatten().flatten()
}

/// Minimum and maximum zoom of the downloaded archives of one kind (None if there are none).
fn package_zooms(data: &Path, file: fn(&Path, &str) -> PathBuf) -> Option<(u8, u8)> {
    let list = packages::downloaded(data);
    let zoom = |p: &Package, k: &str| meta(&file(data, p.code), k).and_then(|v| v.parse::<u8>().ok());
    let max = list.iter().filter_map(|p| zoom(p, "maxzoom")).max()?;
    let min = list.iter().filter_map(|p| zoom(p, "minzoom")).min().unwrap_or(0);
    Some((min, max))
}

/// Version of the archives of one kind: the most recent modification time (seconds).
/// It goes into the tile URLs, so when an archive changes (a region added, the
/// satellite pruned) the browser does not use the old cached tiles.
fn package_version(data: &Path, file: fn(&Path, &str) -> PathBuf) -> u64 {
    packages::downloaded(data)
        .iter()
        .filter_map(|p| std::fs::metadata(file(data, p.code)).and_then(|m| m.modified()).ok())
        .filter_map(|t| t.duration_since(SystemTime::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())
        .max()
        .unwrap_or(0)
}

/// Versions of the satellite, orthophoto and terrain archives.
pub fn versions(data: &Path) -> (u64, u64, u64) {
    (package_version(data, super::satellite::file), package_version(data, super::ortho::file), package_version(data, super::terrain::file))
}

/// A satellite tile (WEBP) from the packages that touch it.
pub fn sat_tile(data: &Path, z: u8, x: u32, y: u32) -> Result<Option<Vec<u8>>> {
    package_tile(data, z, x, y, super::satellite::file)
}

/// An orthophoto tile (WEBP) from the packages that touch it.
pub fn ortho_tile(data: &Path, z: u8, x: u32, y: u32) -> Result<Option<Vec<u8>>> {
    package_tile(data, z, x, y, super::ortho::file)
}

/// An elevation tile (Terrarium PNG) from the packages that touch it.
pub fn dem_tile(data: &Path, z: u8, x: u32, y: u32) -> Result<Option<Vec<u8>>> {
    package_tile(data, z, x, y, super::terrain::file)
}

/// Maximum zoom of the downloaded terrain (None if there is none).
pub fn dem_info(data: &Path) -> Option<u8> {
    package_zooms(data, super::terrain::file).map(|(_, max)| max)
}

/// Minimum and maximum zoom of the downloaded satellite imagery (None if there is
/// none). A partial archive (only zoom 14, while the conversion finishes) has a
/// high minimum: nothing is shown below it.
pub fn sat_info(data: &Path) -> Option<(u8, u8)> {
    package_zooms(data, super::satellite::file)
}

/// Minimum zoom, maximum zoom and covered box (union) of the prepared orthophotos.
pub fn ortho_info(data: &Path) -> Option<(u8, u8, [f64; 4])> {
    let (min, max) = package_zooms(data, super::ortho::file)?;
    let mut b = [f64::MAX, f64::MAX, f64::MIN, f64::MIN];
    for p in packages::downloaded(data) {
        let Some(v) = meta(&super::ortho::file(data, p.code), "bounds") else { continue };
        let n: Vec<f64> = v.split(',').filter_map(|s| s.trim().parse().ok()).collect();
        if n.len() == 4 {
            b = [b[0].min(n[0]), b[1].min(n[1]), b[2].max(n[2]), b[3].max(n[3])];
        }
    }
    (b[0] <= b[2]).then_some((min, max, b))
}

/// Maximum zoom and bounding box of the downloaded packages, for the map style.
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

/// The municipality in the active language using the GeoNames names, if places.db knows it.
fn local_city(places: Option<&Connection>, city: &str, lat: f64, lon: f64, lang: &str) -> String {
    if city.is_empty() || lang.is_empty() {
        return city.to_string();
    }
    let Some(c) = places else { return city.to_string() };
    if let Some(n) = places::localize(c, city, lat, lon, lang).ok().flatten() {
        return n;
    }
    // Municipalities written in two languages ("Bolzano - Bozen", "Aosta/Aoste"):
    // each form is tried; the one GeoNames knows gives the name in the active language.
    for part in city.split(" - ").flat_map(|p| p.split('/')) {
        let part = part.trim();
        if part.is_empty() || part == city {
            continue;
        }
        if let Some(n) = places::localize(c, part, lat, lon, lang).ok().flatten() {
            return n;
        }
    }
    city.to_string()
}

fn open_places(data: &Path) -> Option<Connection> {
    let path = super::dir(data).join("places.db");
    path.exists().then(|| Connection::open_with_flags(&path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY).ok()).flatten()
}

/// Addresses with house numbers from the downloaded packages that have them. If
/// the whole query finds nothing (many OSM addresses have no city), the last one
/// or two words are tried as a GeoNames town and the street is searched around it.
/// Street and municipality are shown in language `lang` when they have a translated name.
pub fn search_addresses(data: &Path, q: &str, limit: usize, lang: &str) -> Result<Vec<Place>> {
    let list = packages::downloaded(data);
    let pl = open_places(data);
    let run = |q: &str, near: Option<(f64, f64)>| -> Result<Vec<Place>> {
        let mut out = Vec::new();
        for p in &list {
            if let Some(v) = with(&super::addresses::file(data, p.code), |c| super::addresses::search(c, q, limit, near, lang))? {
                out.extend(v.iter().map(|h| h.place(&local_city(pl.as_ref(), &h.city, h.lat, h.lon, lang), p.code)));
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
        // The town written in any language (Roma, Rome): it is enough that the place search finds it.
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

/// The municipality of a point (for the web search of a point of interest).
pub fn nearest_town(data: &Path, lat: f64, lon: f64, lang: &str) -> Result<Option<String>> {
    let path = super::dir(data).join("places.db");
    Ok(with(&path, |c| places::nearest_town(c, lat, lon, lang))?.flatten())
}

/// Points of interest of the downloaded packages ("distributore esso la caletta"):
/// all the words together, or the last one or two as a locality and the rest around it.
/// Name and municipality in language `lang`, when they have one.
pub fn search_pois(data: &Path, q: &str, limit: usize, lang: &str) -> Result<Vec<Place>> {
    Ok(search_pois_named(data, q, limit, lang)?.into_iter().map(|(p, _)| p).collect())
}

/// Like search_pois, with all the names of each point (in all languages).
pub fn search_pois_named(data: &Path, q: &str, limit: usize, lang: &str) -> Result<Vec<(Place, Vec<String>)>> {
    let list = packages::downloaded(data);
    let pl = open_places(data);
    let run = |q: &str, near: Option<(f64, f64)>| -> Result<Vec<(Place, Vec<String>)>> {
        let mut out = Vec::new();
        for p in &list {
            if let Some(v) = with(&super::addresses::file(data, p.code), |c| super::pois::search(c, q, limit, near, lang))? {
                for mut h in v {
                    let city = local_city(pl.as_ref(), &h.city, h.place.lat, h.place.lon, lang);
                    if !city.is_empty() {
                        h.place.name = format!("{}, {city}", h.place.name);
                    }
                    out.push((h.place, h.names));
                }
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

/// Places in the countries of the downloaded packages only.
pub fn search(data: &Path, q: &str, country: &str, lang: &str, limit: usize) -> Result<Vec<Place>> {
    let allowed = packages::countries(&packages::downloaded(data));
    if allowed.is_empty() {
        return Ok(vec![]);
    }
    let path = super::dir(data).join("places.db");
    Ok(with(&path, |c| places::search(c, q, country, lang, &allowed, limit))?.unwrap_or_default())
}
