// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Ricerca semantica nel motore: riordino dei candidati per significato
//! (fusione dei due ordinamenti) e recupero di pagine affini quando nessuna
//! contiene le parole cercate.

use super::Engine;
use crate::semantic::embed::Embedder;
use crate::semantic::vectors::{self, Vector};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use tantivy::{DocAddress, Searcher};

pub struct Semantic {
    vectors: HashMap<u64, Vector>,
    data: PathBuf,
    /// Vettori medi dei siti, per i siti simili (data/sites.bin), se calcolati.
    sites: Option<crate::semantic::sites::SiteVectors>,
}

/// Il modello si carica una volta sola per processo, anche se i vettori si ricaricano.
static MODEL: OnceLock<Option<Embedder>> = OnceLock::new();

impl Semantic {
    /// Disponibile se ci sono il modello e i vettori delle pagine.
    pub fn load(data: &Path) -> Option<Self> {
        if !crate::semantic::download::is_present(data) {
            return None;
        }
        let vectors = vectors::load(data).ok().filter(|v| !v.is_empty())?;
        Some(Semantic { vectors, data: data.to_path_buf(), sites: crate::semantic::sites::SiteVectors::load(data) })
    }

    pub fn vectors_len(&self) -> usize {
        self.vectors.len()
    }

    fn model(&self) -> Option<&Embedder> {
        MODEL.get_or_init(|| Embedder::load(&self.data, 64).map_err(|e| tracing::warn!("modello semantico: {e}")).ok()).as_ref()
    }

}

impl Engine {
    pub fn set_semantic(&mut self, s: Option<Semantic>) {
        self.semantic = s;
    }

    /// I siti più simili a `host`, con la somiglianza (vuoto se non calcolati).
    pub fn similar_sites(&self, host: &str, n: usize) -> Vec<(String, f32)> {
        self.semantic.as_ref().and_then(|s| s.sites.as_ref()).map(|s| s.similar(host, n)).unwrap_or_default()
    }

    /// Siti con il vettore medio (0 se i siti simili non sono stati calcolati).
    pub fn site_vectors(&self) -> usize {
        self.semantic.as_ref().and_then(|s| s.sites.as_ref()).map_or(0, |s| s.len())
    }

    /// Carica i modelli (semantico e reranker) in anticipo, così la prima ricerca non li aspetta.
    pub fn warm_up(&self) {
        if let Some(model) = self.semantic.as_ref().and_then(|s| s.model()) {
            let _ = model.embed_query("avvio");
        }
        if let Some(v) = &self.visual {
            v.warm_up();
        }
        self.warm_up_rerank();
    }

    fn doc_id(&self, searcher: &Searcher, a: &DocAddress) -> Option<u64> {
        searcher.segment_reader(a.segment_ord).fast_fields().u64("id").ok()?.first(a.doc_id)
    }

    fn allowed(&self, searcher: &Searcher, a: &DocAddress, safe: bool) -> bool {
        let seg = searcher.segment_reader(a.segment_ord);
        let adult = seg.fast_fields().u64("adult").ok().and_then(|c| c.first(a.doc_id)).unwrap_or(0) == 1;
        let host = seg.fast_fields().str("host").ok().flatten().and_then(|c| {
            let ord = c.ords().first(a.doc_id)?;
            let mut s = String::new();
            c.ord_to_str(ord, &mut s).ok()?;
            Some(s)
        });
        let excluded = host.is_some_and(|h| self.boosts().weight_for(&h) <= 0.0);
        !(safe && adult) && !excluded
    }

    /// Riordina `top` per significato; se `recall`, aggiunge pagine affini.
    /// Restituisce quante pagine sono state aggiunte dal recupero.
    pub(crate) fn semantic_rerank(&self, searcher: &Searcher, q: &str, top: &mut Vec<(f32, DocAddress)>, recall: bool, safe: bool) -> usize {
        let Some(s) = &self.semantic else { return 0 };
        let Some(model) = s.model() else { return 0 };
        let Ok(qv) = model.embed_query(q) else { return 0 };
        let cfg = crate::config::current();
        let (recall_min, recall_max, k) = (cfg.semantic.recall_min, cfg.semantic.recall_max, cfg.semantic.fusion_k);
        let mut ids: Vec<Option<u64>> = top.iter().map(|(_, a)| self.doc_id(searcher, a)).collect();
        let mut added = 0;
        if recall && top.len() < 10 {
            let mut best: Vec<(f32, u64)> = s.vectors.iter().map(|(id, v)| (v.cosine(&qv), *id)).filter(|(c, _)| *c >= recall_min).collect();
            best.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (_, id) in best.into_iter().take(recall_max * 2) {
                if added >= recall_max || ids.contains(&Some(id)) {
                    continue;
                }
                if let Ok(Some((addr, _))) = self.find(searcher, id) {
                    if self.allowed(searcher, &addr, safe) {
                        top.push((0.0, addr));
                        ids.push(Some(id));
                        added += 1;
                    }
                }
            }
        }
        let cos: Vec<f32> = ids.iter().map(|id| id.and_then(|i| s.vectors.get(&i)).map_or(-1.0, |v| v.cosine(&qv))).collect();
        let mut by_cos: Vec<usize> = (0..top.len()).collect();
        by_cos.sort_by(|a, b| cos[*b].total_cmp(&cos[*a]));
        let mut cos_rank = vec![0usize; top.len()];
        for (r, i) in by_cos.into_iter().enumerate() {
            cos_rank[i] = r;
        }
        let mut fused: Vec<(f32, DocAddress)> = top
            .iter()
            .enumerate()
            .map(|(r, (_, a))| (1000.0 * (1.0 / (k + r as f32) + 1.0 / (k + cos_rank[r] as f32)), *a))
            .collect();
        // La fusione guarda solo le posizioni: la qualità dei testi conta anche qui.
        self.apply_quality(searcher, &mut fused);
        fused.sort_by(|a, b| b.0.total_cmp(&a.0));
        *top = fused;
        added
    }
}
