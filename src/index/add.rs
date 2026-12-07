// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Aggiornamento dell'indice senza ricostruirlo (scandaglio index --nuove):
//! aggiunge le pagine archiviate che mancano o sono state riscaricate dopo
//! l'ultima costruzione, e toglie quelle uscite dall'archivio. PageRank e
//! quasi-duplicati restano quelli dell'ultima ricostruzione completa: le
//! pagine nuove hanno il PageRank medio finché non si ricostruisce.

use super::docs::{load_ids, Doc};
use super::write::{DocWriter, Extras};
use super::{safesearch, BuildInfo, BUILD_INFO, DUPLICATES};
use anyhow::{Context, Result};
use rusqlite::{params, Connection};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::Instant;
use tantivy::{Index, IndexWriter, Term};
use tracing::info;

/// Testi dei link che citano la pagina, letti dall'archivio (vero = da un altro sito).
fn anchors(conn: &Connection, id: i64, host: &str) -> Result<Vec<(bool, String)>> {
    let mut st = conn.prepare_cached("SELECT l.anchor, u.host FROM links l JOIN urls u ON u.id = l.src WHERE l.dst = ?1 AND l.src != ?1")?;
    let rows = st.query_map(params![id], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = Vec::new();
    for row in rows {
        let (a, h) = row?;
        let a = a.trim();
        if !a.is_empty() {
            out.push((h != host, a.to_string()));
        }
    }
    Ok(out)
}

/// Link in uscita e caratteri del loro testo, per la qualità della pagina.
fn link_stats(conn: &Connection, ids: &[i64]) -> Result<HashMap<i64, (u32, u64)>> {
    let mut st = conn.prepare_cached("SELECT count(*), coalesce(sum(length(anchor)), 0) FROM links WHERE src = ?1")?;
    let mut out = HashMap::new();
    for &id in ids {
        let (n, chars): (u32, i64) = st.query_row(params![id], |r| Ok((r.get(0)?, r.get(1)?)))?;
        if n > 0 {
            out.insert(id, (n, chars.max(0) as u64));
        }
    }
    Ok(out)
}

/// Restituisce quante pagine sono state aggiunte e quante tolte.
pub fn add_new(data: &Path) -> Result<(usize, usize)> {
    let started = Instant::now();
    let dir = data.join("index");
    let index = Index::open_in_dir(&dir).context("indice non trovato: serve prima una ricostruzione completa (scandaglio index)")?;
    crate::text::register_tokenizers(&index);
    let info_path = dir.join(BUILD_INFO);
    let mut info: BuildInfo = serde_json::from_str(&std::fs::read_to_string(&info_path)?)?;
    let schema = index.schema();
    let f_id = schema.get_field("id")?;
    // Un indice costruito prima tiene i suoi campi: le pagine aggiunte qui
    // conservano ancora il testo finché non si ricostruisce tutto.
    if crate::pagetext::text_stored(&schema) {
        info!("l'indice conserva ancora il testo delle pagine: una ricostruzione completa (scandaglio index) lo lascia solo nell'archivio e libera spazio");
    }

    // Pagine nell'indice.
    let reader = index.reader()?;
    let searcher = reader.searcher();
    let mut indexed: HashSet<i64> = HashSet::new();
    for seg in searcher.segment_readers() {
        let col = seg.fast_fields().u64("id")?;
        for doc in seg.doc_ids_alive() {
            if let Some(id) = col.first(doc) {
                indexed.insert(id as i64);
            }
        }
    }

    // I quasi-duplicati scartati dall'ultima ricostruzione restano fuori.
    let dups: HashSet<i64> = std::fs::read_to_string(dir.join(DUPLICATES)).unwrap_or_default().lines().filter_map(|l| l.trim().parse().ok()).collect();
    // Pagine nell'archivio: nuove, riscaricate dopo l'ultima costruzione, uscite.
    let conn = crate::store::open(&data.join("crawl.db"))?;
    let since = info.updated_at.max(info.built_at);
    let mut archived: HashSet<i64> = HashSet::new();
    let mut todo: Vec<i64> = Vec::new();
    {
        let mut st = conn.prepare("SELECT url_id, fetched_at FROM pages")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let (id, fetched): (i64, i64) = (r.get(0)?, r.get(1)?);
            archived.insert(id);
            if dups.contains(&id) {
                continue;
            }
            if !indexed.contains(&id) || fetched > since {
                todo.push(id);
            }
        }
    }
    let gone: Vec<i64> = indexed.iter().filter(|id| !archived.contains(id)).copied().collect();
    info!("aggiornamento dell'indice: {} pagine da aggiungere o rinnovare, {} da togliere", todo.len(), gone.len());

    let mut w: IndexWriter = index.writer(crate::config::current().index.memory_mb.min(256) * 1_048_576)?;
    for id in &gone {
        w.delete_term(Term::from_field_u64(f_id, *id as u64));
    }
    let writer = DocWriter::new(&schema);
    let mut added = 0usize;
    for chunk in todo.chunks(1000) {
        let docs: Vec<Doc> = load_ids(&conn, chunk)?;
        let hosts: HashSet<String> = docs.iter().map(|d| d.host.clone()).collect();
        let extras = Extras { links: link_stats(&conn, chunk)?, adult: safesearch::adult_hosts(data, &hosts) };
        for d in &docs {
            w.delete_term(Term::from_field_u64(f_id, d.id as u64));
            writer.write(&w, d, anchors(&conn, d.id, &d.host)?, 1.0, &extras)?;
            added += 1;
        }
    }
    w.commit()?;
    w.wait_merging_threads()?;

    info.updated_at = chrono::Utc::now().timestamp();
    info.indexed = info.indexed + added - gone.len().min(info.indexed + added);
    info.archived = archived.len();
    std::fs::write(&info_path, serde_json::to_string_pretty(&info)?)?;
    info!("indice aggiornato in {:.1} s: {added} pagine aggiunte o rinnovate, {} tolte", started.elapsed().as_secs_f64(), gone.len());
    Ok((added, gone.len()))
}
