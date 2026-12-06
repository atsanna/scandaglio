//! Indirizzi con numero civico dagli estratti OpenStreetMap di Geofabrik (ODbL):
//! nodi ed edifici con addr:housenumber e addr:street (o addr:place). Il file .pbf
//! del paese si scarica, si legge in due passate (indirizzi, poi coordinate del
//! primo nodo degli edifici) e si butta; resta addresses/<PAESE>.db con la
//! ricerca a testo completo su via, città e CAP.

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
}

fn addr<'a>(tags: impl Iterator<Item = (&'a str, &'a str)>) -> Option<Addr> {
    let mut a = Addr::default();
    let mut place = String::new();
    for (k, v) in tags {
        match k {
            "addr:street" => a.street = v.to_string(),
            "addr:place" => place = v.to_string(),
            "addr:housenumber" => a.number = v.to_string(),
            "addr:city" => a.city = v.to_string(),
            "addr:postcode" => a.postcode = v.to_string(),
            _ => {}
        }
    }
    if a.street.is_empty() {
        a.street = place;
    }
    (!a.number.is_empty() && !a.street.is_empty()).then_some(a)
}

/// Legge il .pbf e scrive il database (lavoro pesante: da chiamare fuori dal runtime async).
fn build_db(pbf: &Path, dest: &Path) -> Result<usize> {
    let tmp = dest.with_extension("db.part");
    let _ = std::fs::remove_file(&tmp);
    let mut db = Connection::open(&tmp)?;
    db.execute_batch(
        "PRAGMA journal_mode = OFF; PRAGMA synchronous = OFF;
         CREATE TABLE addr (id INTEGER PRIMARY KEY, street TEXT NOT NULL, number TEXT NOT NULL, city TEXT NOT NULL, postcode TEXT NOT NULL, lat REAL, lon REAL);
         CREATE TABLE pending (node INTEGER NOT NULL, street TEXT, number TEXT, city TEXT, postcode TEXT);",
    )?;
    super::pois::create(&db)?;
    // Prima passata: indirizzi dei nodi (con le coordinate) e degli edifici (col primo nodo).
    let tx = db.transaction()?;
    {
        let mut node = tx.prepare("INSERT INTO addr (street, number, city, postcode, lat, lon) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
        let mut way = tx.prepare("INSERT INTO pending VALUES (?1, ?2, ?3, ?4, ?5)")?;
        let mut poi = tx.prepare("INSERT INTO poi (name, kind, brand, city, lat, lon) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
        let mut poi_way = tx.prepare("INSERT INTO pending_poi VALUES (?1, ?2, ?3, ?4, ?5)")?;
        let mut err = None;
        ElementReader::from_path(pbf)?.for_each(|e| {
            let r = match &e {
                Element::Node(n) => addr(n.tags()).map(|a| node.execute(params![a.street, a.number, a.city, a.postcode, n.lat(), n.lon()])),
                Element::DenseNode(n) => addr(n.tags()).map(|a| node.execute(params![a.street, a.number, a.city, a.postcode, n.lat(), n.lon()])),
                Element::Way(w) => addr(w.tags()).and_then(|a| w.refs().next().map(|first| way.execute(params![first, a.street, a.number, a.city, a.postcode]))),
                Element::Relation(_) => None,
            };
            // Punti di interesse: nodi con le loro coordinate, edifici col primo nodo.
            let p = match &e {
                Element::Node(n) => super::pois::from_tags(n.tags()).map(|(nm, k, b, c)| poi.execute(params![nm, k, b, c, n.lat(), n.lon()])),
                Element::DenseNode(n) => super::pois::from_tags(n.tags()).map(|(nm, k, b, c)| poi.execute(params![nm, k, b, c, n.lat(), n.lon()])),
                Element::Way(w) => super::pois::from_tags(w.tags()).and_then(|(nm, k, b, c)| w.refs().next().map(|first| poi_way.execute(params![first, nm, k, b, c]))),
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
    let wanted: HashSet<i64> = db.prepare("SELECT node FROM pending UNION SELECT node FROM pending_poi")?.query_map([], |r| r.get(0))?.collect::<Result<_, _>>()?;
    info!("indirizzi: {} edifici con indirizzo, cerco le coordinate", wanted.len());
    // Seconda passata: le coordinate dei nodi che servono agli edifici.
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
        let mut ins = tx.prepare("INSERT INTO addr (street, number, city, postcode, lat, lon) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
        let mut sel = tx.prepare("SELECT node, street, number, city, postcode FROM pending")?;
        let rows = sel.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?)))?;
        for row in rows {
            let (node, street, number, city, postcode) = row?;
            if let Some((lat, lon)) = coords.get(&node) {
                ins.execute(params![street, number, city, postcode, lat, lon])?;
            }
        }
        let mut ins = tx.prepare("INSERT INTO poi (name, kind, brand, city, lat, lon) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
        let mut sel = tx.prepare("SELECT node, name, kind, brand, city FROM pending_poi")?;
        let rows = sel.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, String>(4)?)))?;
        for row in rows {
            let (node, name, kind, brand, city) = row?;
            if let Some((lat, lon)) = coords.get(&node) {
                ins.execute(params![name, kind, brand, city, lat, lon])?;
            }
        }
    }
    tx.commit()?;
    let pois = super::pois::finish(&db)?;
    info!("indirizzi: {pois} punti di interesse");
    db.execute_batch(
        "DROP TABLE pending;
         CREATE VIRTUAL TABLE addr_fts USING fts5(street, city, postcode, content='addr', content_rowid='id', tokenize='unicode61 remove_diacritics 2');
         INSERT INTO addr_fts(addr_fts) VALUES ('rebuild');
         VACUUM;",
    )?;
    let n = db.query_row("SELECT count(*) FROM addr", [], |r| r.get::<_, i64>(0))? as usize;
    drop(db);
    std::fs::rename(&tmp, dest)?;
    Ok(n)
}

/// Indirizzo dell'estratto OpenStreetMap del paese (Geofabrik).
pub fn source_url(p: &Package) -> String {
    format!("{GEOFABRIK}/{}-latest.osm.pbf", p.geofabrik)
}

/// Scarica l'estratto del paese e costruisce addresses/<PAESE>.db.
pub async fn import(data: &Path, p: &Package) -> Result<usize> {
    std::fs::create_dir_all(dir(data))?;
    let pbf = dir(data).join(format!("{}.osm.pbf", p.code));
    let url = source_url(p);
    info!("indirizzi {}: scarico {url}", p.code);
    super::fetch::download(&super::fetch::client()?, &url, &pbf, "indirizzi").await?;
    let dest = file(data, p.code);
    let pbf2 = pbf.clone();
    let n = tokio::task::spawn_blocking(move || build_db(&pbf2, &dest)).await.context("lettura del file OSM interrotta")??;
    std::fs::remove_file(&pbf)?;
    info!("indirizzi {}: {n} indirizzi", p.code);
    Ok(n)
}

/// Il numero civico nella ricerca ("10", "10a", "10/b") e le altre parole.
fn split(q: &str) -> (Option<String>, Vec<String>) {
    let mut number = None;
    let mut words = Vec::new();
    for w in q.split(|c: char| c.is_whitespace() || c == ',') .filter(|w| !w.is_empty()) {
        let starts_digit = w.chars().next().is_some_and(|c| c.is_ascii_digit());
        if number.is_none() && starts_digit && w.len() <= 8 {
            number = Some(w.to_lowercase());
        } else {
            // Come il tokenizzatore dell'indice: «ir-Repubblika» sono due parole.
            words.extend(w.split(|c: char| !c.is_alphanumeric()).filter(|p| p.chars().count() >= 2).map(String::from));
        }
    }
    (number, words)
}

/// Indirizzi che corrispondono alla ricerca: solo se c'è un numero civico.
/// Prima le parole intere, poi come prefissi; senza doppioni (lo stesso civico
/// può essere sia un nodo sia un edificio). `near`: solo entro ~15 km da quel
/// punto, più vicini prima (quando la città è stata riconosciuta a parte).
pub fn search(db: &Connection, q: &str, country: &str, limit: usize, near: Option<(f64, f64)>) -> Result<Vec<Place>> {
    let (Some(number), words) = split(q) else { return Ok(vec![]) };
    if words.is_empty() {
        return Ok(vec![]);
    }
    let lead: i64 = number.chars().take_while(|c| c.is_ascii_digit()).collect::<String>().parse().unwrap_or(0);
    let (lat, lon) = near.unwrap_or((0.0, 0.0));
    let box_ = if near.is_some() { 0.15 } else { 400.0 };
    let mut out: Vec<Place> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for prefix in [false, true] {
        let fts = words.iter().map(|w| format!("\"{}\"{}", w.replace('"', ""), if prefix { "*" } else { "" })).collect::<Vec<_>>().join(" ");
        let mut st = db.prepare_cached(
            "SELECT a.street, a.number, a.city, a.postcode, a.lat, a.lon FROM addr_fts JOIN addr a ON a.id = addr_fts.rowid
             WHERE addr_fts MATCH ?1 AND a.lat BETWEEN ?5 - ?7 AND ?5 + ?7 AND a.lon BETWEEN ?6 - ?7 AND ?6 + ?7
             ORDER BY (lower(a.number) = ?2) DESC, bm25(addr_fts, 10.0, 1.0, 1.0), abs(CAST(a.number AS INTEGER) - ?3),
                      (a.lat - ?5) * (a.lat - ?5) + (a.lon - ?6) * (a.lon - ?6)
             LIMIT ?4",
        )?;
        let rows = st.query_map(params![fts, number, lead, (limit * 3) as i64, lat, lon, box_], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, f64>(4)?, r.get::<_, f64>(5)?))
        })?;
        for row in rows {
            let (street, num, city, postcode, lat, lon) = row?;
            if out.len() >= limit || !seen.insert((street.to_lowercase(), num.to_lowercase(), city.to_lowercase())) {
                continue;
            }
            let place = [postcode, city].iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(" ");
            let name = if place.is_empty() { format!("{street} {num}") } else { format!("{street} {num}, {place}") };
            out.push(Place { name, lat, lon, kind: "X.ADDR".into(), country: country.to_string(), population: 0 });
        }
        if out.len() >= limit {
            break;
        }
    }
    Ok(out)
}

/// La ricerca senza le ultime `n` parole (che si provano come città).
pub fn without_last_words(q: &str, n: usize) -> Option<(String, String)> {
    let parts: Vec<&str> = q.split_whitespace().collect();
    // Almeno una parola deve restare oltre alla località («farmacia siniscola»).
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
    fn numero_e_parole() {
        let (n, w) = split("via Roma 10, Cagliari");
        assert_eq!(n.as_deref(), Some("10"));
        assert_eq!(w, vec!["via", "Roma", "Cagliari"]);
        assert_eq!(split("Triq ir-Repubblika 222").1, vec!["Triq", "ir", "Repubblika"]);
        assert_eq!(split("corso Vittorio Emanuele II 23/b").0.as_deref(), Some("23/b"));
        assert!(split("piazza Yenne").0.is_none());
        assert_eq!(without_last_words("via Roma 10 Quartu Sant'Elena", 2), Some(("via Roma 10".into(), "Quartu Sant'Elena".into())));
        assert_eq!(without_last_words("via Roma 10", 1), None, "una località non comincia con una cifra");
        assert_eq!(without_last_words("farmacia siniscola", 1), Some(("farmacia".into(), "siniscola".into())));
    }
}
