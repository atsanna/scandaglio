//! Costruzione dell'indice: dall'archivio del crawler all'indice tantivy.
//! Passi: pagine (docs), grafo dei link e PageRank (graph), quasi-duplicati
//! (dedup), scrittura (write). L'indice nuovo sostituisce il vecchio solo a
//! costruzione finita.

mod dedup;
mod docs;
mod graph;
mod quality;
pub mod safesearch;
mod schema;
mod write;

use graph::pagerank;
use schema::schema;

use crate::text;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Instant;
use tantivy::store::{Compressor, ZstdCompressor};
use tantivy::{Index, IndexSettings, IndexWriter};
use tracing::info;

/// Riepilogo dell'ultima costruzione, salvato accanto all'indice (index/build.json).
#[derive(Serialize, Deserialize, Default, Clone)]
pub struct BuildInfo {
    pub built_at: i64,
    pub seconds: f64,
    pub archived: usize,
    pub indexed: usize,
    pub duplicates: usize,
    pub links: usize,
}

pub const BUILD_INFO: &str = "build.json";

pub fn build(data: &Path, semantic: bool) -> Result<()> {
    let started = Instant::now();
    let db = data.join("crawl.db");
    anyhow::ensure!(db.exists(), "archivio del crawler non trovato: lancia prima `crawl`");
    // store::open aggiorna anche gli archivi creati da versioni precedenti.
    let conn = crate::store::open(&db).context("apertura dell'archivio")?;
    let (docs, id_to_idx) = docs::load_docs(&conn)?;
    let n = docs.len();
    info!("{n} pagine distinte nell'archivio");
    anyhow::ensure!(n > 0, "nessuna pagina da indicizzare");

    let graph = graph::link_graph(&conn, &docs, &id_to_idx)?;
    info!("{} link fra pagine archiviate", graph.edges.len());
    let pr = pagerank(n, &graph.edges, 40);
    let dup = dedup::near_duplicates(&docs, &pr);
    let dups = dup.iter().filter(|x| **x).count();
    info!("{dups} quasi-duplicati scartati");

    let dir_new = data.join("index.new");
    if dir_new.exists() {
        std::fs::remove_dir_all(&dir_new)?;
    }
    std::fs::create_dir_all(&dir_new)?;
    let schema = schema();
    // Testo conservato compresso con zstd a blocchi grandi: circa metà spazio di LZ4.
    let settings = IndexSettings {
        docstore_compression: Compressor::Zstd(ZstdCompressor { compression_level: Some(9) }),
        docstore_blocksize: 65_536,
        ..Default::default()
    };
    let index = Index::builder().schema(schema.clone()).settings(settings).create_in_dir(&dir_new)?;
    text::register_tokenizers(&index);
    let mut w: IndexWriter = index.writer(300_000_000)?;
    let hosts: std::collections::HashSet<String> = docs.iter().map(|d| d.host.clone()).collect();
    let extras = write::Extras { links: quality::link_stats(&conn)?, adult: safesearch::adult_hosts(data, &hosts) };
    info!("{} siti per adulti secondo la lista SafeSearch", extras.adult.len());
    let langs = write::write_docs(&mut w, &schema, &docs, graph.anchors, &pr, &dup, &extras)?;
    w.commit()?;
    w.wait_merging_threads()?;

    let info = BuildInfo {
        built_at: chrono::Utc::now().timestamp(),
        seconds: started.elapsed().as_secs_f64(),
        archived: n,
        indexed: n - dups,
        duplicates: dups,
        links: graph.edges.len(),
    };
    if semantic && crate::semantic::download::is_present(data) {
        let kept: Vec<(u64, u64, &str, &str)> = docs
            .iter()
            .zip(&dup)
            .filter(|(_, d)| !**d)
            .map(|(d, _)| (d.id as u64, d.simhash, d.title.as_str(), d.body.as_str()))
            .collect();
        crate::semantic::index_vectors(data, &kept)?;
    }
    std::fs::write(dir_new.join(BUILD_INFO), serde_json::to_string_pretty(&info)?)?;
    swap_in(data)?;

    let mut langs: Vec<_> = langs.into_iter().collect();
    langs.sort_by(|a, b| b.1.cmp(&a.1));
    let top: Vec<String> = langs.iter().take(12).map(|(l, c)| format!("{l} {c}")).collect();
    info!("indice pronto: {} documenti · lingue: {}", info.indexed, top.join(", "));
    Ok(())
}

/// index.new prende il posto di index.
fn swap_in(data: &Path) -> Result<()> {
    let (dir, dir_new, dir_old) = (data.join("index"), data.join("index.new"), data.join("index.old"));
    if dir_old.exists() {
        std::fs::remove_dir_all(&dir_old)?;
    }
    if dir.exists() {
        std::fs::rename(&dir, &dir_old)?;
    }
    std::fs::rename(&dir_new, &dir)?;
    if dir_old.exists() {
        std::fs::remove_dir_all(&dir_old)?;
    }
    Ok(())
}
