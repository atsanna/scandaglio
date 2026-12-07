// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Luoghi da GeoNames (CC BY 4.0): l'Italia completa (IT.zip) e le città del
//! mondo con più di 500 abitanti (cities500.zip), in data/mappe/places.db con
//! ricerca a testo completo su nome, nome senza accenti e nomi alternativi.

use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params, Connection};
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


/// Indirizzo di un file di GeoNames (paese o staterello: «IT», «SM»…).
pub fn source_url(f: &str) -> String {
    format!("{BASE}/{f}.zip")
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
         CREATE VIRTUAL TABLE names USING fts5(name, ascii, alt, tokenize = 'unicode61 remove_diacritics 2');
         CREATE TABLE local(id INTEGER NOT NULL, lang TEXT NOT NULL, name TEXT NOT NULL, pref INTEGER NOT NULL);",
    )?;
    let mut total = 0;
    for f in files {
        let url = source_url(f);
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
        // Nomi nelle lingue dell'interfaccia (Roma, Rome, Rom…): solo per i file di un paese.
        if f.len() == 2 {
            match local_names(&client, &mut db, f).await {
                Ok(k) => info!("mappe: {f}, {k} nomi nelle lingue dell'interfaccia"),
                Err(e) => tracing::warn!("mappe: nomi alternativi di {f} non scaricati: {e:#}"),
            }
        }
    }
    db.execute_batch("CREATE INDEX local_id ON local(id, lang);")?;
    drop(db);
    std::fs::rename(&tmp, dir.join("places.db"))?;
    Ok(total)
}

/// Lingue dell'interfaccia di cui si tengono i nomi dei luoghi.
const UI_LANGS: [&str; 6] = ["it", "en", "fr", "de", "es", "pt"];

/// Scarica i nomi alternativi del paese (alternatenames/<CC>.zip di GeoNames) e
/// tiene quelli nelle lingue dell'interfaccia, senza nomi storici o colloquiali.
async fn local_names(client: &reqwest::Client, db: &mut Connection, cc: &str) -> Result<usize> {
    let url = format!("{BASE}/alternatenames/{cc}.zip");
    let zip_bytes = client.get(&url).send().await?.error_for_status()?.bytes().await?;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(zip_bytes.to_vec()))?;
    let mut file = zip.by_name(&format!("{cc}.txt")).with_context(|| format!("{cc}.txt non trovato nello zip"))?;
    let mut text = String::new();
    file.read_to_string(&mut text)?;
    let tx = db.transaction()?;
    let mut n = 0;
    {
        let mut ins = tx.prepare("INSERT INTO local(id, lang, name, pref) VALUES (?1, ?2, ?3, ?4)")?;
        for line in text.lines() {
            // alternateNameId, geonameid, lingua, nome, preferito, breve, colloquiale, storico, …
            let c: Vec<&str> = line.split('\t').collect();
            if c.len() < 8 || !UI_LANGS.contains(&c[2]) || c[6] == "1" || c[7] == "1" {
                continue;
            }
            let Ok(id) = c[1].parse::<i64>() else { continue };
            ins.execute(params![id, c[2], c[3], i64::from(c[4] == "1")])?;
            n += 1;
        }
    }
    tx.commit()?;
    Ok(n)
}

/// Espressione SQL del nome nella lingua ?L (il preferito, poi il più corto), se
/// places.db ha i nomi locali; altrimenti il nome di GeoNames.
fn name_sql(db: &Connection, lang_param: &str) -> String {
    let has = db.query_row("SELECT 1 FROM sqlite_master WHERE name = 'local'", [], |_| Ok(())).is_ok();
    if has {
        format!("COALESCE((SELECT l.name FROM local l WHERE l.id = p.id AND l.lang = {lang_param} ORDER BY l.pref DESC, length(l.name) LIMIT 1), p.name)")
    } else {
        "p.name".to_string()
    }
}

/// Il nome nella lingua `lang` del centro abitato chiamato `city` più vicino al
/// punto (entro mezzo grado): per mostrare il comune di un indirizzo o di un punto
/// di interesse nella lingua attiva («Bolzano» → «Bozen»).
pub fn localize(db: &Connection, city: &str, lat: f64, lon: f64, lang: &str) -> Result<Option<String>> {
    let terms: Vec<String> = city.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| format!("\"{w}\"")).collect();
    if terms.is_empty() {
        return Ok(None);
    }
    let name = name_sql(db, "?5");
    let mut st = db.prepare_cached(&format!(
        "SELECT {name} FROM names JOIN places p ON p.id = names.rowid
         WHERE names MATCH ?1 AND lower(p.name) = lower(?2) AND substr(p.kind, 1, 1) = 'P'
           AND p.lat BETWEEN ?3 - 0.5 AND ?3 + 0.5 AND p.lon BETWEEN ?4 - 0.5 AND ?4 + 0.5
         ORDER BY (p.lat - ?3) * (p.lat - ?3) + (p.lon - ?4) * (p.lon - ?4) LIMIT 1"
    ))?;
    Ok(st.query_row(params![terms.join(" "), city.trim(), lat, lon, lang], |r| r.get::<_, String>(0)).optional()?)
}

/// Luoghi che corrispondono alla ricerca: prima le città e i luoghi più abitati,
/// poi quelli del paese preferito.
pub fn search(db: &Connection, q: &str, country: &str, lang: &str, allowed: &[&str], limit: usize) -> Result<Vec<Place>> {
    let terms: Vec<String> = q.split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(|w| format!("\"{w}\"")).collect();
    if terms.is_empty() {
        return Ok(vec![]);
    }
    let fts = terms.join(" ");
    let name = name_sql(db, "?6");
    let mut st = db.prepare_cached(&format!(
        "SELECT {name}, p.lat, p.lon, p.kind, p.country, p.population FROM names JOIN places p ON p.id = names.rowid
         WHERE names MATCH ?1 AND p.country IN (SELECT value FROM json_each(?5))
         ORDER BY (lower(p.name) = lower(?2) OR lower({name}) = lower(?2)) DESC, (p.country = ?3) DESC, (substr(p.kind, 1, 1) = 'P') DESC, p.population DESC
         LIMIT ?4"
    ))?;
    let allowed = serde_json::to_string(allowed)?;
    let rows = st.query_map(params![fts, q.trim(), country, limit as i64, allowed, lang], |r| {
        Ok(Place { name: r.get(0)?, lat: r.get(1)?, lon: r.get(2)?, kind: r.get(3)?, country: r.get(4)?, population: r.get(5)? })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Il comune (o la città) di un punto: fra i centri abitati con popolazione nota
/// entro circa 25 km, quello con la distanza più piccola pesata sulla grandezza
/// (così vicino al Pantheon vince Roma e non la Città del Vaticano). Frazioni,
/// quartieri e località (PPLX, PPLL…) restano fuori.
pub fn nearest_town(db: &Connection, lat: f64, lon: f64, lang: &str) -> Result<Option<String>> {
    let name = name_sql(db, "?3");
    let mut st = db.prepare_cached(&format!(
        "SELECT {name}, p.lat, p.lon, p.population FROM places p
         WHERE lat BETWEEN ?1 - 0.25 AND ?1 + 0.25 AND lon BETWEEN ?2 - 0.3 AND ?2 + 0.3
           AND kind IN ('P.PPL', 'P.PPLA', 'P.PPLA2', 'P.PPLA3', 'P.PPLA4', 'P.PPLC') AND population > 0"
    ))?;
    let rows = st.query_map(params![lat, lon, lang], |r| Ok((r.get::<_, String>(0)?, r.get::<_, f64>(1)?, r.get::<_, f64>(2)?, r.get::<_, i64>(3)?)))?;
    let k = lat.to_radians().cos();
    let mut best: Option<(f64, String)> = None;
    for row in rows {
        let (name, la, lo, pop) = row?;
        let d = ((la - lat).powi(2) + ((lo - lon) * k).powi(2)).sqrt();
        let score = d / ((pop as f64) + 10.0).ln();
        if best.as_ref().is_none_or(|(b, _)| score < *b) {
            best = Some((score, name));
        }
    }
    Ok(best.map(|(_, n)| n))
}
