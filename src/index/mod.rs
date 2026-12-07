// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Index build: from the crawler archive to the tantivy index.
//! Steps: light page catalog (docs), link graph and PageRank (graph),
//! near-duplicates (dedup), batched writing (write). The new index replaces
//! the old one only once the build is complete.

mod add;
mod dedup;
mod docs;
mod graph;
mod quality;
pub mod safesearch;
mod schema;
mod write;

pub use add::add_new;
use graph::pagerank;
pub(crate) use schema::schema;

use crate::text;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::time::Instant;
use tantivy::store::{Compressor, ZstdCompressor};
use tantivy::{Index, IndexSettings, IndexWriter};
use tracing::info;

/// Summary of the last build, saved next to the index (index/build.json).
#[derive(Serialize, Deserialize, Default, Clone)]
pub struct BuildInfo {
    pub built_at: i64,
    pub seconds: f64,
    pub archived: usize,
    pub indexed: usize,
    pub duplicates: usize,
    pub links: usize,
    /// Last update without a rebuild (index --new), 0 if never.
    #[serde(default)]
    pub updated_at: i64,
}

pub const BUILD_INFO: &str = "build.json";
/// Pages discarded as near-duplicates by the last rebuild (ids, one per line):
/// the incremental update does not put them back in the index.
pub const DUPLICATES: &str = "duplicati.txt";

/// An empty index, if there is none yet (new install, before the first
/// crawl): so the search server starts anyway and shows zero results until
/// the first indexing replaces it.
pub fn ensure_empty(data: &Path) -> Result<()> {
    let dir = data.join("index");
    if dir.join("meta.json").exists() {
        return Ok(());
    }
    std::fs::create_dir_all(&dir)?;
    let index = Index::builder().schema(schema()).create_in_dir(&dir)?;
    text::register_tokenizers(&index);
    let mut w: IndexWriter = index.writer(15_000_000)?;
    w.commit()?;
    info!("empty index created in {} (filled by the first crawl and the first indexing)", dir.display());
    Ok(())
}

pub fn build(data: &Path) -> Result<()> {
    let started = Instant::now();
    let cfg = crate::config::current();
    let ic = &cfg.index;
    let db = data.join("crawl.db");
    anyhow::ensure!(db.exists(), "crawler archive not found: run `crawl` first");
    // store::open also upgrades archives created by earlier versions.
    let conn = crate::store::open(&db).context("opening the archive")?;
    let cat = docs::load_catalog(&conn)?;
    let n = cat.len();
    info!("{n} distinct pages in the archive, {} sites", cat.hosts.len());
    anyhow::ensure!(n > 0, "no pages to index");

    let edges = graph::edges(&conn, &cat)?;
    let links = edges.len();
    info!("{links} links between archived pages");
    let pr = pagerank(n, &edges, ic.pagerank_iterations);
    drop(edges);
    let dup = if ic.near_duplicates { dedup::near_duplicates(&cat.metas, &pr) } else { vec![false; n] };
    let dups = dup.iter().filter(|x| **x).count();
    info!("{dups} near-duplicates discarded");

    let dir_new = data.join("index.new");
    if dir_new.exists() {
        std::fs::remove_dir_all(&dir_new)?;
    }
    std::fs::create_dir_all(&dir_new)?;
    let schema = schema();
    // Stored fields (not the text, which stays in the archive) compressed with zstd in large blocks: about half the space of LZ4.
    let settings = IndexSettings {
        docstore_compression: Compressor::Zstd(ZstdCompressor { compression_level: Some(9) }),
        docstore_blocksize: 65_536,
        ..Default::default()
    };
    let index = Index::builder().schema(schema.clone()).settings(settings).create_in_dir(&dir_new)?;
    text::register_tokenizers(&index);
    let memory = ic.memory_mb * 1_048_576;
    let mut w: IndexWriter = if ic.threads > 0 { index.writer_with_num_threads(ic.threads, memory)? } else { index.writer(memory)? };
    let hosts: std::collections::HashSet<String> = cat.hosts.iter().cloned().collect();
    let extras = write::Extras { links: quality::link_stats(&conn)?, adult: safesearch::adult_hosts(data, &hosts) };
    drop(hosts);
    info!("{} adult sites according to the SafeSearch list", extras.adult.len());

    let writer = write::DocWriter::new(&schema);
    let kept = n - dups;
    let mut langs: std::collections::HashMap<String, usize> = Default::default();
    let (mut after, mut written) = (0i64, 0usize);
    loop {
        let batch = docs::load_batch(&conn, after, ic.batch_pages)?;
        let Some(last) = batch.last() else { break };
        after = last.id;
        for d in &batch {
            let Some(&idx) = cat.id_to_idx.get(&d.id) else { continue };
            if cat.metas[idx as usize].id != d.id || dup[idx as usize] {
                continue;
            }
            let anchors = graph::anchors_for(&conn, &cat, idx)?;
            writer.write(&w, d, anchors, pr[idx as usize] * n as f64, &extras)?;
            *langs.entry(if d.lang.is_empty() { "?".into() } else { d.lang.clone() }).or_default() += 1;
            written += 1;
        }
        info!("written {written} pages of {kept}");
    }
    w.commit()?;
    w.wait_merging_threads()?;

    let info = BuildInfo {
        built_at: chrono::Utc::now().timestamp(),
        seconds: started.elapsed().as_secs_f64(),
        archived: n,
        indexed: written,
        duplicates: dups,
        links,
        updated_at: 0,
    };
    let dup_ids: Vec<String> = cat.metas.iter().zip(&dup).filter(|(_, d)| **d).map(|(m, _)| m.id.to_string()).collect();
    std::fs::write(dir_new.join(DUPLICATES), dup_ids.join("\n"))?;
    std::fs::write(dir_new.join(BUILD_INFO), serde_json::to_string_pretty(&info)?)?;
    swap_in(data)?;

    let mut langs: Vec<_> = langs.into_iter().collect();
    langs.sort_by(|a, b| b.1.cmp(&a.1));
    let top: Vec<String> = langs.iter().take(12).map(|(l, c)| format!("{l} {c}")).collect();
    info!("index ready: {} documents · languages: {}", info.indexed, top.join(", "));
    Ok(())
}

/// index.new replaces index.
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
