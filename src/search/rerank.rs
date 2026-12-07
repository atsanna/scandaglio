// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Reranker in the engine: for the top `rerank.top_n` candidates the cross-encoder
//! rereads query and passage (title and start of the text) and its judgement is
//! blended with the existing order (`rerank.weight`). The model is loaded only
//! once, on first use, and stays in memory. If it is missing, already busy with
//! `rerank.max_parallel` searches, or doesn't answer within `rerank.budget_ms`,
//! the order stays as before, without errors (if time runs out halfway, only the
//! results already scored are reordered).

use super::query::ParsedQuery;
use super::Engine;
use crate::semantic::download::{rerank_dir, rerank_present};
use crate::semantic::rerank::CrossEncoder;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{mpsc, Arc, OnceLock};
use std::time::{Duration, Instant};
use tantivy::schema::Value;
use tantivy::{DocAddress, Searcher, TantivyDocument};
use tracing::{info, warn};

/// The model, loaded on first use (None if loading failed).
static MODEL: OnceLock<Option<Arc<CrossEncoder>>> = OnceLock::new();
/// Reranks in progress, including those past their time budget that are finishing their batch.
static BUSY: AtomicUsize = AtomicUsize::new(0);

/// The model, if present; loads it the first time (on the GPU if the [gpu] plan allows it).
fn model(data: &Path, name: &str) -> Option<Arc<CrossEncoder>> {
    if let Some(m) = MODEL.get() {
        return m.clone();
    }
    // A missing model is not cached: if downloaded later, it is used without a restart.
    if !rerank_present(data, name) {
        return None;
    }
    MODEL
        .get_or_init(|| {
            let dir = rerank_dir(data, name);
            let started = Instant::now();
            let loaded = match crate::gpu::plan(&crate::gpu::detect(), cfg!(feature = "cuda")) {
                crate::gpu::Plan::Gpu { index, .. } => CrossEncoder::load(&dir, Some(index)).or_else(|e| {
                    warn!("reranker: GPU not usable ({e}), using the CPU");
                    CrossEncoder::load(&dir, None)
                }),
                crate::gpu::Plan::Cpu { .. } => CrossEncoder::load(&dir, None),
            };
            match loaded {
                Ok(m) => {
                    info!("reranker {name} loaded in {} ms", started.elapsed().as_millis());
                    Some(Arc::new(m))
                }
                Err(e) => {
                    warn!("reranker {name} not loaded: {e:#}");
                    None
                }
            }
        })
        .clone()
}

/// Frees the BUSY slot when the computation ends, even on error.
struct Slot;

impl Drop for Slot {
    fn drop(&mut self) {
        BUSY.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Passage scores, computed in batches on a separate thread (spawn_blocking if
/// there is a runtime) and awaited at most until `budget`. Returns the scores
/// that arrived in time, from the first passage on: if time runs out halfway
/// only the first ones are reordered. The computation stops as soon as nobody is waiting.
fn scores_within(data: PathBuf, q: String, passages: Vec<String>, budget: Duration) -> Vec<f32> {
    let cfg = crate::config::current();
    let r = &cfg.rerank;
    if BUSY.fetch_add(1, Ordering::SeqCst) >= r.max_parallel {
        BUSY.fetch_sub(1, Ordering::SeqCst);
        return vec![];
    }
    let slot = Slot;
    let (name, tokens, batch, n) = (r.model.clone(), r.passage_tokens, r.batch.max(1), passages.len());
    let deadline = Instant::now() + budget;
    let (tx, rx) = mpsc::channel::<Vec<f32>>();
    let job = move || {
        let _slot = slot;
        let Some(m) = model(&data, &name) else { return };
        for chunk in passages.chunks(batch) {
            let Ok(s) = m.score(&q, chunk, tokens).map_err(|e| warn!("reranker: {e:#}")) else { return };
            // The waiter has gone (time expired): no point in continuing.
            if tx.send(s).is_err() {
                return;
            }
        }
    };
    match tokio::runtime::Handle::try_current() {
        Ok(h) => drop(h.spawn_blocking(job)),
        Err(_) => drop(std::thread::spawn(job)),
    }
    let mut out = Vec::with_capacity(n);
    while out.len() < n {
        match rx.recv_timeout(deadline.saturating_duration_since(Instant::now())) {
            Ok(s) => out.extend(s),
            Err(_) => break,
        }
    }
    out
}

/// Logistic: from the model's logit to a value between 0 and 1, the same for every query.
fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// New order of the top results (indices in the previous order). The value of
/// each one is `weight` × the model's judgement (logistic of the logit) plus
/// (1 − `weight`) × previous position (1 for the first, towards 0 for the last).
pub(crate) fn blend(logits: &[f32], weight: f32) -> Vec<usize> {
    let n = logits.len().max(1) as f32;
    let w = weight.clamp(0.0, 1.0);
    let value = |i: usize| w * sigmoid(logits[i]) + (1.0 - w) * (1.0 - i as f32 / n);
    let mut order: Vec<usize> = (0..logits.len()).collect();
    order.sort_by(|&a, &b| value(b).total_cmp(&value(a)).then(a.cmp(&b)));
    order
}

/// Query for the model: the text as typed, or only the words if there are operators.
pub(crate) fn model_query(q: &str, pq: &ParsedQuery) -> String {
    if pq.is_plain() { q.trim().to_string() } else { pq.words().join(" ") }
}

/// Passage of a page for the model: title and start of the text. The text is
/// already cut here (about 8 characters per token) to avoid tokenizing useless text.
fn passage(title: &str, body: &str, tokens: usize) -> String {
    let body: String = body.chars().take(tokens * 8).collect();
    if title.is_empty() { body } else { format!("{title}. {body}") }
}

impl Engine {
    /// Reorders the top candidates with the reranker, if enabled; true if it did.
    /// Scores stay those of the positions, so the list stays in descending order.
    pub(crate) fn cross_rerank(&self, searcher: &Searcher, q: &str, top: &mut [(f32, DocAddress)]) -> bool {
        let cfg = crate::config::current();
        let r = &cfg.rerank;
        let n = r.top_n.min(top.len());
        if !r.enabled || n < 2 || q.trim().is_empty() || !rerank_present(&self.data, &r.model) {
            return false;
        }
        let started = Instant::now();
        let budget = Duration::from_millis(r.budget_ms);
        let mut docs = Vec::with_capacity(n);
        for (_, a) in &top[..n] {
            let Ok(doc) = searcher.doc::<TantivyDocument>(*a) else { return false };
            docs.push(doc);
        }
        // The candidates' text from the store, all at once.
        let texts = self.texts_of(&docs.iter().collect::<Vec<_>>());
        let passages: Vec<String> = docs
            .iter()
            .zip(&texts)
            .map(|(d, t)| passage(d.get_first(self.f.title).and_then(|v| v.as_str()).unwrap_or(""), &t.body, r.passage_tokens))
            .collect();
        let logits = scores_within(self.data.clone(), q.to_string(), passages, budget.saturating_sub(started.elapsed()));
        // Only the first scores arrived in time: only those results are reordered.
        let n = logits.len().min(n);
        if n < 2 {
            tracing::debug!("reranker: order unchanged after {} ms", started.elapsed().as_millis());
            return false;
        }
        if tracing::enabled!(tracing::Level::TRACE) {
            for (i, (l, (_, a))) in logits.iter().zip(top.iter()).enumerate() {
                let title = searcher.doc::<TantivyDocument>(*a).ok().and_then(|d| d.get_first(self.f.title).and_then(|v| v.as_str()).map(str::to_string));
                tracing::trace!("reranker: {i:>2} logit {l:>6.2} {}", title.unwrap_or_default());
            }
        }
        let head: Vec<(f32, DocAddress)> = top[..n].to_vec();
        for (slot, i) in blend(&logits[..n], r.weight).into_iter().enumerate() {
            top[slot] = (head[slot].0, head[i].1);
        }
        tracing::debug!("reranker: {n} results reordered in {} ms", started.elapsed().as_millis());
        true
    }

    /// Loads the reranker ahead of time (if enabled), so the first search doesn't wait for it.
    pub(crate) fn warm_up_rerank(&self) {
        let cfg = crate::config::current();
        if cfg.rerank.enabled
            && let Some(m) = model(&self.data, &cfg.rerank.model)
        {
            let _ = m.score("avvio", &["avvio".to_string()], 16);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blends_model_and_order() {
        // Model only: the logit decides.
        assert_eq!(blend(&[-5.0, 3.0, 0.0], 1.0), vec![1, 2, 0]);
        // Previous order only: nothing changes.
        assert_eq!(blend(&[-5.0, 3.0, 0.0], 0.0), vec![0, 1, 2]);
        // Halfway: a clear judgement moves results, an uncertain one doesn't.
        assert_eq!(blend(&[-8.0, 8.0, -8.0, -7.5], 0.5), vec![1, 0, 2, 3]);
        assert_eq!(blend(&[0.1, 0.0, 0.2], 0.5), vec![0, 1, 2]);
        assert!(blend(&[], 0.7).is_empty());
    }

    #[test]
    fn query_and_passage() {
        assert_eq!(model_query(" gatto nero ", &ParsedQuery::parse("gatto nero")), "gatto nero");
        assert_eq!(model_query("gatto site:esempio.it", &ParsedQuery::parse("gatto site:esempio.it")), "gatto");
        assert_eq!(passage("Titolo", "abcdef", 0), "Titolo. ");
        assert_eq!(passage("", "abcdef", 1), "abcdef");
        assert_eq!(passage("T", &"x".repeat(100), 2), format!("T. {}", "x".repeat(16)));
    }
}
