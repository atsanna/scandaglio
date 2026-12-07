// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Addresses with house numbers from the Geofabrik OpenStreetMap extracts (ODbL):
//! nodes and buildings with addr:housenumber and addr:street (or addr:place). The
//! country's .pbf file is downloaded, read in two passes (addresses, then the
//! coordinates of the buildings' first node) and thrown away; what remains is
//! addresses/<COUNTRY>.db with full-text search on street, town and postcode.

use super::packages::Package;
use super::places::Place;
use anyhow::{Context, Result};
use osmpbf::{Element, ElementReader};
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use tracing::info;

const GEOFABRIK: &str = "https://download.geofabrik.de";

pub fn dir(data: &Path) -> PathBuf {
    super::dir(data).join("addresses")
}

pub fn file(data: &Path, code: &str) -> PathBuf {
    dir(data).join(format!("{code}.db"))
}

#[derive(Default)]
struct Addr {
    street: String,
    number: String,
    city: String,
    postcode: String,
    /// The street in the interface languages (`addr:street:xx`), names::encode.
    names: String,
}

/// Translated names of a road (`highway` with `name:xx`): the forms it can be
/// found under in addr:street (name, name in each language) and the names by language.
fn street_names<'a>(tags: impl Iterator<Item = (&'a str, &'a str)>) -> Option<(Vec<String>, String)> {
    let (mut highway, mut name) = (false, String::new());
    let mut names = super::names::Names::new();
    for (k, v) in tags {
        match k {
            "highway" => highway = true,
            "name" => name = v.to_string(),
            _ => {
                if let Some(l) = super::names::lang_of("name", k) {
                    names.insert(l, v.to_string());
                }
            }
        }
    }
    if !highway || names.is_empty() || names.values().all(|v| v.trim() == name.trim()) {
        return None;
    }
    let mut keys: Vec<String> = names.values().chain(std::iter::once(&name)).map(|v| v.trim().to_lowercase()).filter(|v| !v.is_empty()).collect();
    keys.sort();
    keys.dedup();
    Some((keys, super::names::encode(&names)))
}

fn addr<'a>(tags: impl Iterator<Item = (&'a str, &'a str)>) -> Option<Addr> {
    let mut a = Addr::default();
    let mut place = String::new();
    let mut names = super::names::Names::new();
    for (k, v) in tags {
        match k {
            "addr:street" => a.street = v.to_string(),
            "addr:place" => place = v.to_string(),
            "addr:housenumber" => a.number = v.to_string(),
            "addr:city" => a.city = v.to_string(),
            "addr:postcode" => a.postcode = v.to_string(),
            _ => {
                if let Some(l) = super::names::lang_of("addr:street", k) {
                    names.insert(l, v.to_string());
                }
            }
        }
    }
    if a.street.is_empty() {
        a.street = place;
    }
    names.retain(|_, v| v.trim() != a.street.trim());
    a.names = super::names::encode(&names);
    (!a.number.is_empty() && !a.street.is_empty()).then_some(a)
}

/// Reads the .pbf and writes the database (heavy work: call it outside the async runtime).
fn build_db(pbf: &Path, dest: &Path) -> Result<usize> {
    let tmp = dest.with_extension("db.part");
    let _ = std::fs::remove_file(&tmp);
    let mut db = Connection::open(&tmp)?;
    db.execute_batch(
        "PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF;
         CREATE TABLE addr (id INTEGER PRIMARY KEY, street TEXT NOT NULL, number TEXT NOT NULL, city TEXT NOT NULL, postcode TEXT NOT NULL, lat REAL, lon REAL,
                            street_names TEXT NOT NULL DEFAULT '', street_alt TEXT NOT NULL DEFAULT '');
         CREATE TABLE pending (node INTEGER NOT NULL, street TEXT, number TEXT, city TEXT, postcode TEXT, names TEXT);",
    )?;
    super::pois::create(&db)?;
    // First pass: addresses of nodes (with their coordinates) and of buildings
    // (with their first node); roads with translated names (with their first node, for proximity).
    let mut streets: Vec<(i64, Vec<String>, String)> = Vec::new();
    let tx = db.transaction()?;
    {
        let mut node = tx.prepare("INSERT INTO addr (street, number, city, postcode, lat, lon, street_names) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")?;
        let mut way = tx.prepare("INSERT INTO pending VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
        let mut poi = tx.prepare("INSERT INTO poi (name, kind, brand, city, lat, lon, names) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")?;
        let mut poi_way = tx.prepare("INSERT INTO pending_poi VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
        let mut err = None;
        ElementReader::from_path(pbf)?.for_each(|e| {
            let r = match &e {
                Element::Node(n) => addr(n.tags()).map(|a| node.execute(params![a.street, a.number, a.city, a.postcode, n.lat(), n.lon(), a.names])),
                Element::DenseNode(n) => addr(n.tags()).map(|a| node.execute(params![a.street, a.number, a.city, a.postcode, n.lat(), n.lon(), a.names])),
                Element::Way(w) => addr(w.tags()).and_then(|a| w.refs().next().map(|first| way.execute(params![first, a.street, a.number, a.city, a.postcode, a.names]))),
                Element::Relation(_) => None,
            };
            if let Element::Way(w) = &e {
                if let (Some((keys, names)), Some(first)) = (street_names(w.tags()), w.refs().next()) {
                    streets.push((first, keys, names));
                }
            }
            // Points of interest: nodes with their coordinates, buildings with their first node.
            let p = match &e {
                Element::Node(n) => super::pois::from_tags(n.tags()).map(|t| poi.execute(params![t.name, t.kind, t.brand, t.city, n.lat(), n.lon(), t.names])),
                Element::DenseNode(n) => super::pois::from_tags(n.tags()).map(|t| poi.execute(params![t.name, t.kind, t.brand, t.city, n.lat(), n.lon(), t.names])),
                Element::Way(w) => super::pois::from_tags(w.tags()).and_then(|t| w.refs().next().map(|first| poi_way.execute(params![first, t.name, t.kind, t.brand, t.city, t.names]))),
                Element::Relation(_) => None,
            };
            for r in [r, p].into_iter().flatten() {
                if let Err(e) = r {
                    err.get_or_insert(e);
                }
            }
        })?;
        if let Some(e) = err {
            return Err(e.into());
        }
    }
    tx.commit()?;
    let mut wanted: HashSet<i64> = db.prepare("SELECT node FROM pending UNION SELECT node FROM pending_poi")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    wanted.extend(streets.iter().map(|(n, _, _)| *n));
    info!("addresses: {} buildings with an address, looking up coordinates", wanted.len());
    // Second pass: the coordinates of the nodes the buildings need.
    let mut coords: HashMap<i64, (f64, f64)> = HashMap::with_capacity(wanted.len());
    ElementReader::from_path(pbf)?.for_each(|e| match e {
        Element::Node(n) if wanted.contains(&n.id()) => {
            coords.insert(n.id(), (n.lat(), n.lon()));
        }
        Element::DenseNode(n) if wanted.contains(&n.id()) => {
            coords.insert(n.id(), (n.lat(), n.lon()));
        }
        _ => {}
    })?;
    let tx = db.transaction()?;
    {
        let mut ins = tx.prepare("INSERT INTO addr (street, number, city, postcode, lat, lon, street_names) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")?;
        let mut sel = tx.prepare("SELECT node, street, number, city, postcode, names FROM pending")?;
        let rows = sel.query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?))
        })?;
        for row in rows {
            let (node, street, number, city, postcode, names) = row?;
            if let Some((lat, lon)) = coords.get(&node) {
                ins.execute(params![street, number, city, postcode, lat, lon, names])?;
            }
        }
        let mut ins = tx.prepare("INSERT INTO poi (name, kind, brand, city, lat, lon, names) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)")?;
        let mut sel = tx.prepare("SELECT node, name, kind, brand, city, names FROM pending_poi")?;
        let rows = sel.query_map([], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?, r.get::<_, String>(5)?))
        })?;
        for row in rows {
            let (node, name, kind, brand, city, names) = row?;
            if let Some((lat, lon)) = coords.get(&node) {
                ins.execute(params![name, kind, brand, city, lat, lon, names])?;
            }
        }
    }
    tx.commit()?;
    let translated = translate_streets(&mut db, &streets, &coords)?;
    info!("addresses: {} roads with translated names, {translated} addresses with a translated street", streets.len());
    let pois = super::pois::finish(&db)?;
    info!("addresses: {pois} points of interest");
    db.execute_batch(
        "DROP TABLE pending;
         CREATE VIRTUAL TABLE addr_fts USING fts5(street, city, postcode, street_alt, content='addr', content_rowid='id', tokenize='unicode61 remove_diacritics 2');
         INSERT INTO addr_fts(addr_fts) VALUES ('rebuild');
         VACUUM;",
    )?;
    let n = db.query_row("SELECT count(*) FROM addr", [], |r| r.get::<_, i64>(0))? as usize;
    drop(db);
    std::fs::rename(&tmp, dest)?;
    Ok(n)
}

/// Maximum distance (in degrees, ~1 km) between an address and the translated road
/// with the same name: "Via Roma" in Cagliari does not get the German name of the one in Bolzano.
const NEAR_STREET: f64 = 0.01;

/// Gives addresses without their own translated names those of the nearby road
/// with the same name (in any language); fills street_alt for the search. Returns
/// how many addresses have a translated street.
fn translate_streets(db: &mut Connection, streets: &[(i64, Vec<String>, String)], coords: &HashMap<i64, (f64, f64)>) -> Result<usize> {
    let mut by_name: HashMap<&str, Vec<(f64, f64, &str)>> = HashMap::new();
    for (node, keys, names) in streets {
        let Some((lat, lon)) = coords.get(node) else { continue };
        for k in keys {
            by_name.entry(k.as_str()).or_default().push((*lat, *lon, names.as_str()));
        }
    }
    let rows: Vec<(i64, String, f64, f64, String)> = db
        .prepare("SELECT id, street, lat, lon, street_names FROM addr")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
        .collect::<Result<_, _>>()?;
    let tx = db.transaction()?;
    let mut n = 0;
    {
        let mut up = tx.prepare("UPDATE addr SET street_names = ?2, street_alt = ?3 WHERE id = ?1")?;
        for (id, street, lat, lon, own) in rows {
            let names = if own.is_empty() {
                let near = by_name.get(street.trim().to_lowercase().as_str()).and_then(|v| {
                    v.iter()
                        .map(|(la, lo, nm)| ((la - lat).powi(2) + (lo - lon).powi(2), *nm))
                        .filter(|(d, _)| *d <= NEAR_STREET * NEAR_STREET)
                        .min_by(|a, b| a.0.total_cmp(&b.0))
                        .map(|(_, nm)| nm.to_string())
                });
                match near {
                    Some(nm) => nm,
                    None => continue,
                }
            } else {
                own
            };
            let alt: Vec<&str> = super::names::all(&names).filter(|v| !v.eq_ignore_ascii_case(street.trim())).collect();
            up.execute(params![id, names, alt.join(" ")])?;
            n += 1;
        }
    }
    tx.commit()?;
    Ok(n)
}

/// URL of the country's OpenStreetMap extract (Geofabrik).
pub fn source_url(p: &Package) -> String {
    format!("{GEOFABRIK}/{}-latest.osm.pbf", p.geofabrik)
}

/// Downloads the country's extract and builds addresses/<COUNTRY>.db.
pub async fn import(data: &Path, p: &Package) -> Result<usize> {
    std::fs::create_dir_all(dir(data))?;
    let pbf = dir(data).join(format!("{}.osm.pbf", p.code));
    let url = source_url(p);
    info!("addresses {}: downloading {url}", p.code);
    super::fetch::download(&super::fetch::client()?, &url, &pbf, "addresses").await?;
    let dest = file(data, p.code);
    let pbf2 = pbf.clone();
    let n = tokio::task::spawn_blocking(move || build_db(&pbf2, &dest)).await.context("reading of the OSM file interrupted")??;
    std::fs::remove_file(&pbf)?;
    info!("addresses {}: {n} addresses", p.code);
    Ok(n)
}

/// The house number in the query ("10", "10a", "10/b") and the other words.
fn split(q: &str) -> (Option<String>, Vec<String>) {
    let mut number = None;
    let mut words = Vec::new();
    for w in q.split(|c: char| c.is_whitespace() || c == ',') .filter(|w| !w.is_empty()) {
        let starts_digit = w.chars().next().is_some_and(|c| c.is_ascii_digit());
        if number.is_none() && starts_digit && w.len() <= 8 {
            number = Some(w.to_lowercase());
        } else {
            // Like the index tokenizer: "ir-Repubblika" is two words.
            words.extend(w.split(|c: char| !c.is_alphanumeric()).filter(|p| p.chars().count() >= 2).map(String::from));
        }
    }
    (number, words)
}

/// An address found: the place (street in the active language) and the
/// municipality, which the caller can show in the active language using the GeoNames names.
pub struct Hit {
    pub street: String,
    pub number: String,
    pub city: String,
    pub postcode: String,
    pub lat: f64,
    pub lon: f64,
}

impl Hit {
    /// "Via Roma 10, 09100 Cagliari", with the municipality already chosen by the caller.
    pub fn place(&self, city: &str, country: &str) -> Place {
        let place = [self.postcode.as_str(), city].iter().filter(|s| !s.is_empty()).copied().collect::<Vec<_>>().join(" ");
        let name = if place.is_empty() { format!("{} {}", self.street, self.number) } else { format!("{} {}, {place}", self.street, self.number) };
        Place { name, lat: self.lat, lon: self.lon, kind: "X.ADDR".into(), country: country.to_string(), population: 0 }
    }
}

/// Addresses matching the query: only if there is a house number.
/// Whole words first, then as prefixes; without duplicates (the same house number
/// can be both a node and a building). `near`: only within ~15 km of that point,
/// nearest first (when the town was recognised separately). The street is also
/// found by its translated names and is shown in language `lang`, if available.
pub fn search(db: &Connection, q: &str, limit: usize, near: Option<(f64, f64)>, lang: &str) -> Result<Vec<Hit>> {
    let (Some(number), words) = split(q) else { return Ok(vec![]) };
    if words.is_empty() {
        return Ok(vec![]);
    }
    // Archives built before translated names existed: no street_names and street_alt columns.
    let has_names = db.prepare("SELECT 1 FROM pragma_table_info('addr') WHERE name = 'street_names'")?.exists([])?;
    let (names_col, weights) = if has_names { ("a.street_names", "10.0, 1.0, 1.0, 8.0") } else { ("''", "10.0, 1.0, 1.0") };
    let lead: i64 = number.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0);
    let (lat, lon) = near.unwrap_or((0.0, 0.0));
    let box_ = if near.is_some() { 0.15 } else { 400.0 };
    let mut out: Vec<Hit> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for prefix in [false, true] {
        let fts = words.iter().map(|w| format!("\"{}\"{}", w.replace('"', ""), if prefix { "*" } else { "" })).collect::<Vec<_>>().join(" ");
        let sql = format!(
            "SELECT a.street, a.number, a.city, a.postcode, a.lat, a.lon, {names_col} FROM addr_fts JOIN addr a ON a.id = addr_fts.rowid
             WHERE addr_fts MATCH ?1 AND a.lat BETWEEN ?5 - ?7 AND ?5 + ?7 AND a.lon BETWEEN ?6 - ?7 AND ?6 + ?7
             ORDER BY (lower(a.number) = ?2) DESC, bm25(addr_fts, {weights}), abs(CAST(a.number AS INTEGER) - ?3),
                      (a.lat - ?5) * (a.lat - ?5) + (a.lon - ?6) * (a.lon - ?6)
             LIMIT ?4"
        );
        let mut st = db.prepare_cached(&sql)?;
        let rows = st.query_map(params![fts, number, lead, (limit * 3) as i64, lat, lon, box_], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, f64>(4)?, r.get::<_, f64>(5)?, r.get::<_, String>(6)?))
        })?;
        for row in rows {
            let (street, num, city, postcode, lat, lon, names) = row?;
            let street = super::names::display(&street, &names, lang).to_string();
            if out.len() >= limit || !seen.insert((street.to_lowercase(), num.to_lowercase(), city.to_lowercase())) {
                continue;
            }
            out.push(Hit { street, number: num, city, postcode, lat, lon });
        }
        if out.len() >= limit {
            break;
        }
    }
    Ok(out)
}

/// The query without the last `n` words (which are tried as a town).
pub fn without_last_words(q: &str, n: usize) -> Option<(String, String)> {
    let parts: Vec<&str> = q.split_whitespace().collect();
    // At least one word must remain besides the locality ("farmacia siniscola").
    if parts.len() <= n {
        return None;
    }
    let (rest, city) = parts.split_at(parts.len() - n);
    let city = city.join(" ").trim_matches(',').to_string();
    city.chars().next().is_some_and(|c| c.is_alphabetic()).then(|| (rest.join(" ").trim_end_matches(',').to_string(), city))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn number_and_words() {
        let (n, w) = split("via Roma 10, Cagliari");
        assert_eq!(n.as_deref(), Some("10"));
        assert_eq!(w, vec!["via", "Roma", "Cagliari"]);
        assert_eq!(split("Triq ir-Repubblika 222").1, vec!["Triq", "ir", "Repubblika"]);
        assert_eq!(split("corso Vittorio Emanuele II 23/b").0.as_deref(), Some("23/b"));
        assert!(split("piazza Yenne").0.is_none());
        assert_eq!(without_last_words("via Roma 10 Quartu Sant'Elena", 2), Some(("via Roma 10".into(), "Quartu Sant'Elena".into())));
        assert_eq!(without_last_words("via Roma 10", 1), None, "a locality does not start with a digit");
        assert_eq!(without_last_words("farmacia siniscola", 1), Some(("farmacia".into(), "siniscola".into())));
    }

    #[test]
    fn translated_streets() {
        let t = [("highway", "residential"), ("name", "Via Museo - Museumstraße"), ("name:it", "Via Museo"), ("name:de", "Museumstraße")];
        let (keys, names) = street_names(t.into_iter()).unwrap();
        assert_eq!(keys, vec!["museumstraße", "via museo", "via museo - museumstraße"]);
        assert_eq!(names, "de\tMuseumstraße\nit\tVia Museo");
        assert!(street_names([("highway", "primary"), ("name", "Via Roma")].into_iter()).is_none());
        assert!(street_names([("building", "yes"), ("name:de", "Haus")].into_iter()).is_none());
        let a = addr([("addr:street", "Via Museo"), ("addr:housenumber", "5"), ("addr:street:de", "Museumstraße"), ("addr:street:it", "Via Museo")].into_iter()).unwrap();
        assert_eq!(a.names, "de\tMuseumstraße");
    }

    #[test]
    fn street_translated_only_if_near() {
        let mut db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE addr (id INTEGER PRIMARY KEY, street TEXT NOT NULL, number TEXT NOT NULL, city TEXT NOT NULL, postcode TEXT NOT NULL, lat REAL, lon REAL,
                                street_names TEXT NOT NULL DEFAULT '', street_alt TEXT NOT NULL DEFAULT '');
             INSERT INTO addr (street, number, city, postcode, lat, lon) VALUES
                ('Via Roma', '1', 'Bolzano', '', 46.498, 11.354), ('Via Roma', '1', 'Cagliari', '', 39.215, 9.110);
             CREATE VIRTUAL TABLE addr_fts USING fts5(street, city, postcode, street_alt, content='addr', content_rowid='id');",
        )
        .unwrap();
        let streets = vec![(7, vec!["via roma".to_string(), "romstraße".to_string()], "de\tRomstraße\nit\tVia Roma".to_string())];
        let coords = HashMap::from([(7, (46.499, 11.355))]);
        assert_eq!(translate_streets(&mut db, &streets, &coords).unwrap(), 1);
        db.execute_batch("INSERT INTO addr_fts(addr_fts) VALUES ('rebuild');").unwrap();
        let de = search(&db, "romstraße 1", 5, None, "de").unwrap();
        assert_eq!((de.len(), de[0].street.as_str(), de[0].city.as_str()), (1, "Romstraße", "Bolzano"));
        let it = search(&db, "via roma 1", 5, None, "de").unwrap();
        let shown: Vec<(&str, &str)> = it.iter().map(|h| (h.street.as_str(), h.city.as_str())).collect();
        assert!(shown.contains(&("Romstraße", "Bolzano")) && shown.contains(&("Via Roma", "Cagliari")), "{shown:?}");
    }
}
