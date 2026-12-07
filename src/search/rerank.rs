// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Reranker nel motore: per i primi `rerank.top_n` candidati il cross-encoder
//! rilegge domanda e brano (titolo e inizio del testo) e il suo giudizio si
//! mescola all'ordine che c'era (`rerank.weight`). Il modello si carica una
//! volta sola, al primo uso, e resta in memoria. Se manca, se è già occupato da
//! `rerank.max_parallel` ricerche o se non risponde entro `rerank.budget_ms`,
//! l'ordine resta quello di prima, senza errori (se il tempo finisce a metà, si
//! riordinano solo i risultati già valutati).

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

/// Il modello, caricato al primo uso (None se il caricamento è fallito).
static MODEL: OnceLock<Option<Arc<CrossEncoder>>> = OnceLock::new();
/// Riordini in corso, anche quelli che hanno superato il tempo e stanno finendo il lotto.
static BUSY: AtomicUsize = AtomicUsize::new(0);

/// Il modello, se c'è; la prima volta lo carica (sulla scheda grafica se il piano [gpu] lo permette).
fn model(data: &Path, name: &str) -> Option<Arc<CrossEncoder>> {
    if let Some(m) = MODEL.get() {
        return m.clone();
    }
    // Un modello assente non si ricorda: scaricato dopo, si usa senza riavvio.
    if !rerank_present(data, name) {
        return None;
    }
    MODEL
        .get_or_init(|| {
            let dir = rerank_dir(data, name);
            let started = Instant::now();
            let loaded = match crate::gpu::plan(&crate::gpu::detect(), cfg!(feature = "cuda")) {
                crate::gpu::Plan::Gpu { index, .. } => CrossEncoder::load(&dir, Some(index)).or_else(|e| {
                    warn!("reranker: scheda grafica non usabile ({e}), uso il processore");
                    CrossEncoder::load(&dir, None)
                }),
                crate::gpu::Plan::Cpu { .. } => CrossEncoder::load(&dir, None),
            };
            match loaded {
                Ok(m) => {
                    info!("reranker {name} caricato in {} ms", started.elapsed().as_millis());
                    Some(Arc::new(m))
                }
                Err(e) => {
                    warn!("reranker {name} non caricato: {e:#}");
                    None
                }
            }
        })
        .clone()
}

/// Libera il posto in BUSY quando il calcolo finisce, anche per errore.
struct Slot;

impl Drop for Slot {
    fn drop(&mut self) {
        BUSY.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Punteggi dei brani, calcolati a lotti su un thread a parte (spawn_blocking
/// se c'è il runtime) e aspettati al massimo fino a `budget`. Restituisce i
/// punteggi arrivati in tempo, dal primo brano in poi: se il tempo finisce a
/// metà si riordinano solo i primi. Il calcolo si ferma appena nessuno aspetta più.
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
            // Chi aspettava se n'è andato (tempo scaduto): inutile continuare.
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

/// Logistica: dal logit del modello a un valore fra 0 e 1, uguale per ogni ricerca.
fn sigmoid(x: f32) -> f32 {
    1.0 / (1.0 + (-x).exp())
}

/// Nuovo ordine dei primi risultati (indici nell'ordine di prima). Il valore
/// di ciascuno è `weight` × giudizio del modello (logistica del logit) più
/// (1 − `weight`) × posizione di prima (1 il primo, verso 0 l'ultimo).
pub(crate) fn blend(logits: &[f32], weight: f32) -> Vec<usize> {
    let n = logits.len().max(1) as f32;
    let w = weight.clamp(0.0, 1.0);
    let value = |i: usize| w * sigmoid(logits[i]) + (1.0 - w) * (1.0 - i as f32 / n);
    let mut order: Vec<usize> = (0..logits.len()).collect();
    order.sort_by(|&a, &b| value(b).total_cmp(&value(a)).then(a.cmp(&b)));
    order
}

/// Domanda per il modello: il testo scritto, o solo le parole se ci sono operatori.
pub(crate) fn model_query(q: &str, pq: &ParsedQuery) -> String {
    if pq.is_plain() { q.trim().to_string() } else { pq.words().join(" ") }
}

/// Brano di una pagina per il modello: titolo e inizio del testo. Il testo si
/// taglia già qui (circa 8 caratteri per token) per non spezzarne di inutili.
fn passage(title: &str, body: &str, tokens: usize) -> String {
    let body: String = body.chars().take(tokens * 8).collect();
    if title.is_empty() { body } else { format!("{title}. {body}") }
}

impl Engine {
    /// Riordina i primi candidati con il reranker, se acceso; vero se l'ha fatto.
    /// I punteggi restano quelli delle posizioni, così l'elenco resta decrescente.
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
        // Il testo dei candidati dall'archivio, tutto in una volta.
        let texts = self.texts_of(&docs.iter().collect::<Vec<_>>());
        let passages: Vec<String> = docs
            .iter()
            .zip(&texts)
            .map(|(d, t)| passage(d.get_first(self.f.title).and_then(|v| v.as_str()).unwrap_or(""), &t.body, r.passage_tokens))
            .collect();
        let logits = scores_within(self.data.clone(), q.to_string(), passages, budget.saturating_sub(started.elapsed()));
        // Arrivati in tempo solo i primi punteggi: si riordinano solo quei risultati.
        let n = logits.len().min(n);
        if n < 2 {
            tracing::debug!("reranker: ordine invariato dopo {} ms", started.elapsed().as_millis());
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
        tracing::debug!("reranker: {n} risultati riordinati in {} ms", started.elapsed().as_millis());
        true
    }

    /// Carica il reranker in anticipo (se acceso), così la prima ricerca non lo aspetta.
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
    fn mescola_modello_e_ordine() {
        // Solo il modello: decide il logit.
        assert_eq!(blend(&[-5.0, 3.0, 0.0], 1.0), vec![1, 2, 0]);
        // Solo l'ordine di prima: niente cambia.
        assert_eq!(blend(&[-5.0, 3.0, 0.0], 0.0), vec![0, 1, 2]);
        // A metà: un giudizio netto sposta, uno incerto no.
        assert_eq!(blend(&[-8.0, 8.0, -8.0, -7.5], 0.5), vec![1, 0, 2, 3]);
        assert_eq!(blend(&[0.1, 0.0, 0.2], 0.5), vec![0, 1, 2]);
        assert!(blend(&[], 0.7).is_empty());
    }

    #[test]
    fn domanda_e_brano() {
        assert_eq!(model_query(" gatto nero ", &ParsedQuery::parse("gatto nero")), "gatto nero");
        assert_eq!(model_query("gatto site:esempio.it", &ParsedQuery::parse("gatto site:esempio.it")), "gatto");
        assert_eq!(passage("Titolo", "abcdef", 0), "Titolo. ");
        assert_eq!(passage("", "abcdef", 1), "abcdef");
        assert_eq!(passage("T", &"x".repeat(100), 2), format!("T. {}", "x".repeat(16)));
    }
}
