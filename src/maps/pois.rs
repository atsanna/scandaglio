// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Punti di interesse cercabili («distributore esso la caletta»): dal file OSM
//! degli indirizzi si tengono i nodi e gli edifici con un nome (o una marca) e una
//! categoria (amenity, shop, tourism, leisure, historic, office, craft,
//! healthcare). Ogni categoria porta con sé parole di ricerca nelle lingue
//! dell'interfaccia: fuel → distributore, benzina, carburante, fuel, Tankstelle…

use super::places::Place;
use anyhow::Result;
use rusqlite::{params, Connection};

const KEYS: [&str; 8] = ["amenity", "shop", "tourism", "leisure", "historic", "office", "craft", "healthcare"];

/// Un punto di interesse dai tag OSM.
#[derive(Debug, PartialEq)]
pub struct Poi {
    pub name: String,
    pub kind: String,
    pub brand: String,
    pub city: String,
    /// Nomi nelle lingue dell'interfaccia (`name:xx`), in forma di testo (names::encode).
    pub names: String,
}

/// Un punto di interesse dai tag OSM: nome, categoria, marca, comune e nomi tradotti.
pub fn from_tags<'a>(tags: impl Iterator<Item = (&'a str, &'a str)>) -> Option<Poi> {
    let (mut name, mut brand, mut city, mut kind) = (String::new(), String::new(), String::new(), String::new());
    let mut names = super::names::Names::new();
    let mut rank = KEYS.len();
    for (k, v) in tags {
        match k {
            "name" => name = v.to_string(),
            "brand" => brand = v.to_string(),
            "addr:city" => city = v.to_string(),
            _ => {
                if let Some(l) = super::names::lang_of("name", k) {
                    names.insert(l, v.to_string());
                } else if let Some(r) = KEYS.iter().position(|x| *x == k) {
                    if r < rank && v != "yes" && v != "no" {
                        rank = r;
                        kind = v.to_string();
                    }
                }
            }
        }
    }
    if kind.is_empty() || (name.is_empty() && brand.is_empty() && names.is_empty()) || matches!(kind.as_str(), "bench" | "waste_basket" | "vending_machine" | "parking_entrance") {
        return None;
    }
    if name.is_empty() {
        name = if brand.is_empty() { names.values().next().cloned().unwrap_or_default() } else { brand.clone() };
    }
    // Un nome tradotto uguale a quello locale non serve.
    names.retain(|_, v| v.trim() != name.trim());
    Some(Poi { name, kind, brand, city, names: super::names::encode(&names) })
}

/// Parole di ricerca della categoria, nelle sei lingue (oltre al nome della categoria stessa).
pub fn words(kind: &str) -> &'static str {
    match kind {
        "fuel" => "distributore benzina carburante benzinaio gasolio rifornimento fuel petrol gas station essence station-service tankstelle gasolinera combustible posto combustível",
        "charging_station" => "ricarica colonnina elettrica charging station recharge ladestation carga carregamento",
        "restaurant" | "fast_food" | "food_court" => "ristorante pizzeria trattoria mangiare restaurant pizza essen restaurante comida",
        "cafe" => "bar caffè caffetteria café coffee kaffee cafetería",
        "bar" | "pub" | "biergarten" => "bar pub birreria locale kneipe",
        "ice_cream" => "gelateria gelato ice cream glacier eis heladería sorveteria",
        "pharmacy" => "farmacia pharmacy chemist pharmacie apotheke",
        "hospital" | "clinic" | "doctors" => "ospedale clinica pronto soccorso medico hospital clinic hôpital krankenhaus klinik",
        "dentist" => "dentista dentist dentiste zahnarzt",
        "supermarket" | "convenience" => "supermercato alimentari market spesa supermarket grocery supermarché lebensmittel supermercado mercado",
        "bakery" => "panetteria forno panificio bakery boulangerie bäckerei panadería padaria",
        "hotel" | "guest_house" | "hostel" | "motel" | "apartment" => "albergo hotel pensione alloggio b&b hôtel unterkunft alojamiento",
        "camp_site" | "caravan_site" => "campeggio camping camper campingplatz acampamento",
        "bank" => "banca bank banque banco",
        "atm" => "bancomat atm prelievo cash geldautomat cajero multibanco",
        "post_office" => "posta ufficio postale post office poste correos correios",
        "police" => "polizia carabinieri questura police polizei policía polícia",
        "fire_station" => "vigili del fuoco pompieri fire station pompiers feuerwehr bomberos bombeiros",
        "townhall" => "comune municipio town hall mairie rathaus ayuntamiento câmara",
        "school" | "kindergarten" => "scuola asilo school école schule escuela escola",
        "university" | "college" => "università ateneo university université universität universidad universidade",
        "library" => "biblioteca library bibliothèque bibliothek",
        "place_of_worship" => "chiesa parrocchia santuario church église kirche iglesia igreja",
        "museum" | "gallery" => "museo galleria museum musée",
        "theatre" | "cinema" => "teatro cinema theatre cinéma theater kino cine",
        "parking" | "parking_space" => "parcheggio parking parkplatz aparcamiento estacionamento",
        "car_repair" | "car" => "officina meccanico autosalone garage auto werkstatt taller oficina",
        "hairdresser" | "beauty" => "parrucchiere barbiere estetista hairdresser coiffeur friseur peluquería cabeleireiro",
        "clothes" | "shoes" => "abbigliamento vestiti scarpe clothes shoes vêtements kleidung ropa roupa",
        "attraction" | "viewpoint" | "monument" | "memorial" | "castle" | "archaeological_site" | "ruins" => "attrazione monumento castello panorama sito archeologico nuraghe attraction monument castle sehenswürdigkeit",
        "beach_resort" | "marina" => "spiaggia stabilimento porto marina beach plage strand playa praia",
        "veterinary" => "veterinario vet vétérinaire tierarzt",
        "car_wash" => "autolavaggio car wash lavage waschanlage",
        _ => "",
    }
}

/// Categoria tradotta di una categoria OSM (le stesse chiavi di maps.poi.* e
/// dello script della mappa), per le schede dei risultati.
pub fn group(kind: &str) -> Option<&'static str> {
    Some(match kind {
        "restaurant" | "fast_food" | "food_court" => "food",
        "cafe" | "ice_cream" => "cafe",
        "bar" | "pub" | "biergarten" | "nightclub" => "bar",
        "hotel" | "hostel" | "guest_house" | "motel" | "camp_site" | "alpine_hut" => "hotel",
        "museum" | "gallery" | "arts_centre" => "museum",
        "theatre" | "cinema" => "theatre",
        "attraction" | "viewpoint" | "artwork" | "monument" | "memorial" | "castle" | "ruins" | "archaeological_site" => "sight",
        "place_of_worship" | "church" | "cathedral" | "chapel" => "worship",
        "school" | "kindergarten" | "university" | "college" => "school",
        "library" => "library",
        "hospital" | "clinic" | "doctors" => "hospital",
        "pharmacy" => "pharmacy",
        "dentist" | "veterinary" => "health",
        "supermarket" | "convenience" | "marketplace" => "grocery",
        "clothes" | "shoes" | "shop" | "department_store" | "mall" | "books" | "bakery" | "butcher" | "florist" | "hairdresser" | "jewelry" | "electronics" | "hardware" | "gift" => "shop",
        "park" | "garden" | "playground" | "nature_reserve" => "park",
        "beach_resort" | "marina" | "swimming_pool" => "beach",
        "station" | "train_station" | "halt" => "station",
        "bus_station" | "bus_stop" => "bus",
        "ferry_terminal" => "transport",
        "parking" => "parking",
        "fuel" | "charging_station" => "fuel",
        "bank" | "atm" | "bureau_de_change" => "bank",
        "post_office" => "post",
        "police" | "fire_station" => "police",
        "townhall" | "courthouse" | "embassy" | "community_centre" => "townhall",
        "sports_centre" | "stadium" | "pitch" | "fitness_centre" | "golf_course" => "sport",
        _ => return None,
    })
}

/// Crea le tabelle dei punti di interesse in un archivio degli indirizzi.
pub fn create(db: &Connection) -> Result<()> {
    db.execute_batch(
        "CREATE TABLE poi (id INTEGER PRIMARY KEY, name TEXT NOT NULL, kind TEXT NOT NULL, brand TEXT NOT NULL, city TEXT NOT NULL, lat REAL, lon REAL, names TEXT NOT NULL DEFAULT '');
         CREATE TABLE pending_poi (node INTEGER NOT NULL, name TEXT, kind TEXT, brand TEXT, city TEXT, names TEXT NOT NULL DEFAULT '');",
    )?;
    Ok(())
}

/// Indice a testo completo: nome, marca, parole della categoria, comune, nomi tradotti.
pub fn finish(db: &Connection) -> Result<usize> {
    db.execute_batch(
        "DROP TABLE pending_poi;
         CREATE VIRTUAL TABLE poi_fts USING fts5(name, brand, words, city, alt, tokenize='unicode61 remove_diacritics 2');",
    )?;
    let mut n = 0;
    let rows: Vec<(i64, String, String, String, String, String)> = db
        .prepare("SELECT id, name, kind, brand, city, names FROM poi")?
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)))?
        .collect::<Result<_, _>>()?;
    let mut ins = db.prepare("INSERT INTO poi_fts (rowid, name, brand, words, city, alt) VALUES (?1, ?2, ?3, ?4, ?5, ?6)")?;
    for (id, name, kind, brand, city, names) in rows {
        let alt = super::names::all(&names).collect::<Vec<_>>().join(" ");
        ins.execute(params![id, name, brand, format!("{} {}", kind.replace('_', " "), words(&kind)), city, alt])?;
        n += 1;
    }
    Ok(n)
}

/// Un punto di interesse trovato: il luogo da mostrare (nome nella lingua
/// attiva) e tutti i suoi nomi, per riconoscere la ricerca esatta in qualsiasi lingua.
pub struct Hit {
    pub place: Place,
    pub city: String,
    pub names: Vec<String>,
}

/// Punti di interesse che contengono tutte le parole della ricerca (anche in un
/// nome tradotto); `near`: solo entro ~15 km da quel punto, i più vicini prima.
/// Il nome mostrato è quello della lingua `lang`, se c'è; il comune lo aggiunge chi chiama.
pub fn search(db: &Connection, q: &str, limit: usize, near: Option<(f64, f64)>, lang: &str) -> Result<Vec<Hit>> {
    if db.query_row("SELECT 1 FROM sqlite_master WHERE name = 'poi_fts'", [], |_| Ok(())).is_err() {
        return Ok(vec![]);
    }
    let words: Vec<String> = q.split(|c: char| !c.is_alphanumeric()).filter(|w| w.chars().count() >= 2).map(|w| format!("\"{w}\"*")).collect();
    if words.is_empty() {
        return Ok(vec![]);
    }
    // Archivi fatti prima dei nomi tradotti: senza colonna names.
    let has_names = db.prepare("SELECT 1 FROM pragma_table_info('poi') WHERE name = 'names'")?.exists([])?;
    let names_col = if has_names { "p.names" } else { "''" };
    let weights = if has_names { "5.0, 3.0, 1.0, 2.0, 4.0" } else { "5.0, 3.0, 1.0, 2.0" };
    let (lat, lon) = near.unwrap_or((0.0, 0.0));
    let box_ = if near.is_some() { 0.15 } else { 400.0 };
    let sql = format!(
        "SELECT p.name, p.kind, p.city, p.lat, p.lon, {names_col} FROM poi_fts JOIN poi p ON p.id = poi_fts.rowid
         WHERE poi_fts MATCH ?1 AND p.lat BETWEEN ?2 - ?4 AND ?2 + ?4 AND p.lon BETWEEN ?3 - ?4 AND ?3 + ?4
         ORDER BY bm25(poi_fts, {weights}) + ((p.lat - ?2) * (p.lat - ?2) + (p.lon - ?3) * (p.lon - ?3)) * 50.0
         LIMIT ?5"
    );
    let mut st = db.prepare_cached(&sql)?;
    let rows = st.query_map(params![words.join(" "), lat, lon, box_, limit as i64], |r| {
        let (name, kind, city, names): (String, String, String, String) = (r.get(0)?, r.get(1)?, r.get(2)?, r.get(5)?);
        let shown = super::names::display(&name, &names, lang).to_string();
        let mut all: Vec<String> = vec![name];
        all.extend(super::names::all(&names).map(String::from));
        Ok(Hit {
            place: Place { name: shown, lat: r.get(3)?, lon: r.get(4)?, kind: format!("S.{kind}"), country: String::new(), population: 0 },
            city,
            names: all,
        })
    })?;
    Ok(rows.collect::<Result<_, _>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dai_tag() {
        let t = [("amenity", "fuel"), ("brand", "Esso"), ("addr:city", "Siniscola")];
        assert_eq!(from_tags(t.into_iter()), Some(Poi { name: "Esso".into(), kind: "fuel".into(), brand: "Esso".into(), city: "Siniscola".into(), names: String::new() }));
        let t = [("tourism", "attraction"), ("name", "Colosseo"), ("name:en", "Colosseum"), ("name:de", "Kolosseum"), ("name:it", "Colosseo"), ("name:ru", "Колизей")];
        let p = from_tags(t.into_iter()).unwrap();
        assert_eq!(p.names, "de\tKolosseum\nen\tColosseum");
        assert_eq!(from_tags([("amenity", "bench"), ("name", "x")].into_iter()), None);
        assert_eq!(from_tags([("amenity", "restaurant")].into_iter()), None);
        assert!(words("fuel").contains("distributore"));
    }
}
