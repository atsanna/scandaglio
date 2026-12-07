// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Statistiche per sito sull'indice, per l'amministrazione.

use super::Engine;
use anyhow::Result;
use std::collections::HashMap;

/// Pagine nell'indice e PageRank medio di un sito.
#[derive(Default, Clone, Copy)]
pub struct SiteIndexStats {
    pub docs: u64,
    pub avg_pagerank: f64,
}

impl Engine {
    /// Per ogni sito: quante pagine sono nell'indice e con che PageRank medio.
    /// Pagine e PageRank medio di ogni sito dell'indice. Si calcola una volta per
    /// indice, scorrendo il dizionario dei siti in sequenza.
    pub fn site_stats(&self) -> Result<HashMap<String, SiteIndexStats>> {
        if let Some(s) = self.site_stats.get() {
            return Ok(s.clone());
        }
        let searcher = self.reader.searcher();
        let mut acc: HashMap<String, (u64, f64)> = HashMap::new();
        for seg in searcher.segment_readers() {
            let Some(hosts) = seg.fast_fields().str("host")? else { continue };
            let pr = seg.fast_fields().f64("pagerank")?.first_or_default_col(0.0);
            let mut per_ord = vec![(0u64, 0f64); hosts.num_terms()];
            for doc in 0..seg.max_doc() {
                if seg.is_deleted(doc) {
                    continue;
                }
                if let Some(ord) = hosts.ords().first(doc) {
                    let e = &mut per_ord[ord as usize];
                    e.0 += 1;
                    e.1 += pr.get_val(doc);
                }
            }
            let mut stream = hosts.dictionary().stream()?;
            while stream.advance() {
                let (n, sum) = per_ord[stream.term_ord() as usize];
                if n > 0 {
                    let e = acc.entry(String::from_utf8_lossy(stream.key()).into_owned()).or_default();
                    e.0 += n;
                    e.1 += sum;
                }
            }
        }
        let out: HashMap<String, SiteIndexStats> =
            acc.into_iter().map(|(h, (n, sum))| (h, SiteIndexStats { docs: n, avg_pagerank: sum / n.max(1) as f64 })).collect();
        let _ = self.site_stats.set(out.clone());
        Ok(out)
    }

    /// Dimensione dell'indice in segmenti, per la panoramica.
    pub fn segments(&self) -> usize {
        self.reader.searcher().segment_readers().len()
    }
}
