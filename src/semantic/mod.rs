// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Semantic search: the multilingual-e5-small model (local, with candle)
//! turns pages and queries into vectors that represent their meaning.
//! Vectors are computed separately (scandaglio vectors), after the index, at
//! low priority and saving progress: with a million pages the first run takes
//! hours, then only new or changed pages are computed.

pub mod download;
pub mod embed;
pub mod rerank;
pub mod sites;
pub mod vectors;

use anyhow::{Context, Result};
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};
use tantivy::schema::{Field, Value};
use tantivy::{DocAddress, TantivyDocument};
use tracing::info;
use vectors::Vector;

/// How often the vectors computed so far are saved (the server reloads them).
const CHECKPOINT: Duration = Duration::from_secs(20 * 60);

/// Text from which a page vector is computed.
pub fn passage(title: &str, body: &str) -> String {
    format!("passage: {title}. {}", body.chars().take(1200).collect::<String>())
}

unsafe extern "C" {
    fn nice(inc: std::ffi::c_int) -> std::ffi::c_int;
}

/// Lowers the process priority, so as not to slow down the rest of the computer.
pub fn lower_priority() {
    // SAFETY: nice() only changes the priority of this process.
    unsafe {
        nice(19);
    }
}

/// Where the page text is read from: the archive, or the index if it is one
/// built earlier that still stores it.
struct Texts {
    id: Field,
    title: Field,
    body: Field,
    stored: bool,
    archive: crate::pagetext::Archive,
}

impl Texts {
    /// (id, title, body) of several index documents, with a single archive read.
    fn of(&self, searcher: &tantivy::Searcher, addrs: &[DocAddress]) -> Result<Vec<(u64, String, String)>> {
        let mut out = Vec::with_capacity(addrs.len());
        for a in addrs {
            let d: TantivyDocument = searcher.doc(*a)?;
            let get = |field| d.get_first(field).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let body = if self.stored { get(self.body) } else { String::new() };
            out.push((d.get_first(self.id).and_then(|v| v.as_u64()).unwrap_or(0), get(self.title), body));
        }
        if !self.stored {
            let ids: Vec<u64> = out.iter().map(|x| x.0).collect();
            let mut texts = self.archive.texts(&ids)?;
            for x in &mut out {
                x.2 = texts.remove(&x.0).map(|t| t.body).unwrap_or_default();
            }
        }
        Ok(out)
    }
}

/// Loads the vector model on the GPU if the configuration and the CUDA build
/// allow it (with a batch size suited to its memory), otherwise on the CPU
/// with `cpu_batch` texts per batch. `what` is used in log messages.
pub fn load_embedder(data: &Path, tokens: usize, cpu_batch: usize, what: &str) -> Result<(embed::Embedder, usize)> {
    let plan = crate::gpu::plan(&crate::gpu::detect(), cfg!(feature = "cuda"));
    Ok(match &plan {
        crate::gpu::Plan::Gpu { index, name, batch } => match embed::Embedder::load_on(data, tokens, Some(*index)) {
            Ok(m) => {
                info!("{what} on GPU {index}: {name}, batches of {batch}");
                (m, *batch)
            }
            Err(e) => {
                tracing::warn!("GPU not usable ({e}): using the CPU");
                (embed::Embedder::load(data, tokens)?, cpu_batch.max(1))
            }
        },
        crate::gpu::Plan::Cpu { why } => {
            info!("{what} on the CPU ({why})");
            (embed::Embedder::load(data, tokens)?, cpu_batch.max(1))
        }
    })
}

/// After the vectors: mean site vectors (similar sites) and quality scores.
fn after_vectors(data: &Path) {
    match sites::build(data, crate::config::current().semantic.similar_min_pages) {
        Ok(n) => info!("similar sites: mean vectors of {n} sites"),
        Err(e) => tracing::warn!("similar sites not computed: {e:#}"),
    }
    refresh_quality(data);
}

/// Quality scores from the saved vectors (a few seconds), if enabled.
fn refresh_quality(data: &Path) {
    if crate::config::current().quality.enabled {
        match crate::quality::build(data) {
            Ok(s) => info!("text quality: {}", s.describe()),
            Err(e) => tracing::warn!("quality scores not computed: {e:#}"),
        }
    }
}

/// Computes the missing or changed vectors of the index pages and removes
/// those of pages no longer indexed. Returns how many it computed.
pub fn compute(data: &Path) -> Result<usize> {
    let cfg = crate::config::current();
    let sc = &cfg.semantic;
    anyhow::ensure!(download::is_present(data), "semantic model missing: run `scandaglio model` first");
    let _lock = crate::lock::Lock::take(data, crate::lock::VECTORS, "vector computation")?;
    if sc.low_priority {
        lower_priority();
    }
    if sc.threads > 0 {
        let _ = rayon::ThreadPoolBuilder::new().num_threads(sc.threads).build_global();
    }
    let index = tantivy::Index::open_in_dir(data.join("index")).context("index not found: run `scandaglio index` first")?;
    let schema = index.schema();
    let texts = Texts {
        id: schema.get_field("id")?,
        title: schema.get_field("title")?,
        body: schema.get_field("body")?,
        stored: crate::pagetext::text_stored(&schema),
        archive: crate::pagetext::Archive::new(data),
    };
    let reader = index.reader()?;
    let searcher = reader.searcher();
    let old = vectors::load(data).unwrap_or_default();
    let mut out: HashMap<u64, Vector> = HashMap::with_capacity(searcher.num_docs() as usize);
    let mut todo: Vec<(u64, DocAddress)> = Vec::new();
    for (ord, seg) in searcher.segment_readers().iter().enumerate() {
        let alive: Vec<DocAddress> = seg.doc_ids_alive().map(|doc| DocAddress::new(ord as u32, doc)).collect();
        for chunk in alive.chunks(500) {
            for (a, (id, title, body)) in chunk.iter().zip(texts.of(&searcher, chunk)?) {
                let sh = crate::text::simhash(&passage(&title, &body));
                match old.get(&id) {
                    Some(v) if v.simhash == sh => {
                        out.insert(id, v.clone());
                    }
                    _ => todo.push((sh, *a)),
                }
            }
        }
    }
    drop(old);
    info!("vectors: {} reused, {} to compute", out.len(), todo.len());
    if todo.is_empty() {
        vectors::save(data, &out)?;
        drop(out);
        after_vectors(data);
        return Ok(0);
    }
    let (model, batch) = load_embedder(data, sc.passage_tokens, sc.batch, "vectors")?;
    let (started, mut saved) = (Instant::now(), Instant::now());
    let mut done = 0usize;
    for chunk in todo.chunks(batch) {
        let addrs: Vec<DocAddress> = chunk.iter().map(|(_, a)| *a).collect();
        let mut ids = Vec::with_capacity(chunk.len());
        let mut passages = Vec::with_capacity(chunk.len());
        for ((sh, _), (id, title, body)) in chunk.iter().zip(texts.of(&searcher, &addrs)?) {
            ids.push((id, *sh));
            passages.push(passage(&title, &body));
        }
        for ((id, sh), v) in ids.into_iter().zip(model.embed(&passages)?) {
            out.insert(id, Vector::from_f32(sh, &v));
        }
        done += chunk.len();
        if saved.elapsed() >= CHECKPOINT {
            vectors::save(data, &out)?;
            refresh_quality(data);
            saved = Instant::now();
        }
        if done % (batch * 50) < chunk.len() || done == todo.len() {
            let rate = done as f64 / started.elapsed().as_secs_f64().max(0.1);
            let left = (todo.len() - done) as f64 / rate.max(0.001);
            info!("vectors: {done}/{} ({rate:.0} per second, done in about {:.0} minutes)", todo.len(), left / 60.0);
        }
    }
    vectors::save(data, &out)?;
    drop(out);
    after_vectors(data);
    Ok(todo.len())
}
