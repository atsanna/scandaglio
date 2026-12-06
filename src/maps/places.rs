//! Luoghi da GeoNames (CC BY 4.0): l'Italia completa (IT.zip) e le città del
//! mondo con più di 500 abitanti (cities500.zip), in data/mappe/places.db con
//! ricerca a testo completo su nome, nome senza accenti e nomi alternativi.

use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use serde::Serialize;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;
use tracing::info;

const BASE: &str = "https://download.geonames.org/export/dump";

#[derive(Serialize, Clone, Debug)]
pub struct Place {
    pub name: String,
    pub lat: f64,
    pub lon: f64,
    /// Classe e codice GeoNames (P.PPL città, H.LK lago, T.MT monte…).
    pub kind: String,
    pub country: String,
    pub population: i64,
}

/// Scarica e importa i file indicati (per esempio ["IT", "cities500"]) in places.db.
pub async fn import(dir: &Path, files: &[String]) -> Result<usize> {
    let client = reqwest::Client::builder().user_agent(crate::crawl::user_agent()).build()?;
    let tmp = dir.join("places.db.part");
    let _ = std::fs::remove_file(&tmp);
    let mut db = Connection::open(&tmp)?;
    db.execute_batch(
        "PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;
         CREATE TABLE places(id INTEGER PRIMARY KEY, name TEXT, lat REAL, lon REAL, kind TEXT, country TEXT, population INTEGER);
         CREATE VIRTUAL TABLE names USING fts5(name, ascii, alt, tokenize = 'unicode61 remove_diacritics 2');",
    )?;
    let mut total = 0;
    for f in files {
        let url = format!("{BASE}/{f}.zip");
        let zip_bytes = client.get(&url).send().await?.error_for_status()?.bytes().await?;
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes.to_vec()))?;
        let mut file = zip.by_name(&format!("{f}.txt")).with_context(|| format!("{f}.txt non trovato nello zip"))?;
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        let tx = db.transaction()?;
        let mut n = 0;
        for line in BufReader::new(text.as_bytes()).lines() {
            let line = line?;
            let c: Vec<&str> = line.split('\t').collect();
            if c.len() < 15 {
                continue;
            }
            let (Ok(id), Ok(lat), Ok(lon)) = (c[0].parse::<i64>(), c[4].parse::<f64>(), c[5].parse::<f64>()) else { continue };
            let pop: i64 = c[14].parse().unwrap_or(0);
            let kind = format!("{}.{}", c[6], c[7]);
            let added = tx.execute(
                "INSERT OR IGNORE INTO places(id, name, lat, lon, kind, country, population) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![id, c[1], lat, lon, kind, c[8], pop],
            )?;
            if added > 0 {
                tx.execute("INSERT INTO names(rowid, name, ascii, alt) VALUES (?1, ?2, ?3, ?4)", params![id, c[1], c[2], c[3].replace(',', " ")])?;
                n += 1;
            }
        }
        tx.commit()?;
        info!("mappe: {f}, {n} luoghi");
        total += n;
    }
    drop(db);
    std::fs::rename(&tmp, dir.join("places.db"))?;
    Ok(total)
}

/// Luoghi che corrispondono alla ricerca: prima le città e i luoghi più abitati,
/// poi quelli del paese preferito.
pub fn search(db: &Connection, q: &str, country: &str, allowed: &[&str], limit: usize) -> Result<Vec<Place>> {
    let terms: Vec<String> = q.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| format!("\"{w}\"")).collect();
    if terms.is_empty() {
        return Ok(vec![]);
    }
    let fts = terms.join(" ");
    let mut st = db.prepare_cached(
        "SELECT p.name, p.lat, p.lon, p.kind, p.country, p.population FROM names JOIN places p ON p.id = names.rowid
         WHERE names MATCH ?1 AND p.country IN (SELECT value FROM json_each(?5))
         ORDER BY (lower(p.name) = lower(?2)) DESC, (p.country = ?3) DESC, (substr(p.kind, 1, 1) = 'P') DESC, p.population DESC
         LIMIT ?4",
    )?;
    let allowed = serde_json::to_string(allowed)?;
    let rows = st.query_map(params![fts, q.trim(), country, limit as i64, allowed], |r| {
        Ok(Place { name: r.get(0)?, lat: r.get(1)?, lon: r.get(2)?, kind: r.get(3)?, country: r.get(4)?, population: r.get(5)? })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}
