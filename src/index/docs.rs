// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Pagine dell'archivio da indicizzare, una sola per URL finale. Con milioni
//! di pagine non si tengono tutte in memoria: un primo passaggio leggero
//! (catalogo: id, sito, simhash) serve a PageRank e quasi-duplicati; il testo
//! si legge poi a lotti, al momento della scrittura.

use crate::urlnorm;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::hash_map::DefaultHasher;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use url::Url;

pub(crate) struct Doc {
    pub(crate) id: i64,
    pub(crate) url: String,
    pub(crate) host: String,
    pub(crate) title: String,
    pub(crate) description: String,
    pub(crate) headings: String,
    pub(crate) body: String,
    pub(crate) lang: String,
    pub(crate) published: i64,
    /// Quando è stata scaricata: data mostrata nella copia cache.
    pub(crate) fetched_at: i64,
    pub(crate) rich: String,
    pub(crate) images: String,
    pub(crate) og_image: String,
    pub(crate) filetype: String,
    /// Tracker di terze parti distinti (trackers::UNKNOWN se non si sa).
    pub(crate) trackers: i64,
    /// Viene da un pacchetto offline (urls.origin, Kiwix): per la modalità offline.
    pub(crate) offline: bool,
}

/// Dati minimi di una pagina distinta.
pub(crate) struct Meta {
    /// id dell'archivio della pagina che rappresenta l'URL finale.
    pub(crate) id: i64,
    /// Posizione del sito in `Catalog::hosts`.
    pub(crate) host: u32,
    pub(crate) simhash: u64,
    /// Testo abbastanza lungo da confrontarlo con gli altri per i duplicati.
    pub(crate) long: bool,
}

pub(crate) struct Catalog {
    pub(crate) metas: Vec<Meta>,
    pub(crate) hosts: Vec<String>,
    /// Ogni id dell'archivio → pagina distinta (più id possono finire allo stesso URL).
    pub(crate) id_to_idx: HashMap<i64, u32>,
    /// Altri id che finiscono alla stessa pagina, solo per le pagine che ne hanno.
    pub(crate) aliases: HashMap<u32, Vec<i64>>,
}

impl Catalog {
    pub(crate) fn len(&self) -> usize {
        self.metas.len()
    }
}

fn url_key(url: &str) -> u64 {
    let mut h = DefaultHasher::new();
    url.hash(&mut h);
    h.finish()
}

/// Primo passaggio: senza testo, poche decine di byte per pagina.
pub(crate) fn load_catalog(conn: &Connection) -> Result<Catalog> {
    let mut cat = Catalog { metas: Vec::new(), hosts: Vec::new(), id_to_idx: HashMap::new(), aliases: HashMap::new() };
    let mut host_ids: HashMap<String, u32> = HashMap::new();
    let mut by_final: HashMap<u64, u32> = HashMap::new();
    // Il testo compresso si decomprime solo per misurarlo, e non si conserva.
    let mut st = conn.prepare("SELECT url_id, final_url, simhash, body, body_z FROM pages ORDER BY url_id")?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let id: i64 = r.get(0)?;
        let url: String = r.get(1)?;
        let key = url_key(&url);
        if let Some(&i) = by_final.get(&key) {
            cat.id_to_idx.insert(id, i);
            cat.aliases.entry(i).or_default().push(id);
            continue;
        }
        let host = Url::parse(&url).map(|u| urlnorm::host_key(&u)).unwrap_or_default();
        let next = host_ids.len() as u32;
        let h = *host_ids.entry(host.clone()).or_insert_with(|| {
            cat.hosts.push(host);
            next
        });
        let i = cat.metas.len() as u32;
        by_final.insert(key, i);
        cat.id_to_idx.insert(id, i);
        let simhash: i64 = r.get(2)?;
        let long = crate::store::unpack(r.get(3)?, r.get(4)?).len() >= 300;
        cat.metas.push(Meta { id, host: h, simhash: simhash as u64, long });
    }
    Ok(cat)
}

/// Pagine complete con id maggiore di `after`, al massimo `limit`, in ordine di id.
pub(crate) fn load_batch(conn: &Connection, after: i64, limit: usize) -> Result<Vec<Doc>> {
    let mut st = conn.prepare_cached(&format!("{SELECT_DOC} WHERE url_id > ?1 ORDER BY url_id LIMIT ?2"))?;
    let rows = st.query_map(rusqlite::params![after, limit as i64], doc_row)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Pagine complete con questi id.
pub(crate) fn load_ids(conn: &Connection, ids: &[i64]) -> Result<Vec<Doc>> {
    let mut st = conn.prepare_cached(&format!("{SELECT_DOC} WHERE url_id = ?1"))?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        if let Ok(d) = st.query_row(rusqlite::params![id], doc_row) {
            out.push(d);
        }
    }
    Ok(out)
}

const SELECT_DOC: &str = "SELECT url_id, final_url, title, description, headings, body, lang, 0,
        published, fetched_at, rich, images, og_image, filetype, body_z, trackers,
        (SELECT origin IS NOT NULL FROM urls WHERE urls.id = pages.url_id) FROM pages";

fn doc_row(r: &rusqlite::Row) -> rusqlite::Result<Doc> {
    {
        let url: String = r.get(1)?;
        Ok(Doc {
            id: r.get(0)?,
            host: Url::parse(&url).map(|u| urlnorm::host_key(&u)).unwrap_or_default(),
            url,
            title: r.get(2)?,
            description: r.get(3)?,
            headings: r.get(4)?,
            body: crate::store::unpack(r.get(5)?, r.get(14)?),
            lang: r.get(6)?,
            published: r.get(8)?,
            fetched_at: r.get(9)?,
            rich: r.get(10)?,
            images: r.get(11)?,
            og_image: r.get(12)?,
            filetype: r.get(13)?,
            trackers: r.get(15)?,
            offline: r.get::<_, Option<bool>>(16)?.unwrap_or(false),
        })
    }
}

/// Numero di pezzi del percorso: /a/b/c → 3.
pub(crate) fn path_depth(url: &str) -> u64 {
    Url::parse(url)
        .ok()
        .and_then(|u| u.path_segments().map(|s| s.filter(|x| !x.is_empty()).count() as u64))
        .unwrap_or(0)
}
