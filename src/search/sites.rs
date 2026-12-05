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
    pub fn site_stats(&self) -> Result<HashMap<String, SiteIndexStats>> {
        let searcher = self.reader.searcher();
        let mut acc: HashMap<String, (u64, f64)> = HashMap::new();
        for seg in searcher.segment_readers() {
            let Some(hosts) = seg.fast_fields().str("host")? else { continue };
            let pr = seg.fast_fields().f64("pagerank")?.first_or_default_col(0.0);
            let mut per_ord: HashMap<u64, (u64, f64)> = HashMap::new();
            for doc in 0..seg.max_doc() {
                if seg.is_deleted(doc) {
                    continue;
                }
                if let Some(ord) = hosts.ords().first(doc) {
                    let e = per_ord.entry(ord).or_default();
                    e.0 += 1;
                    e.1 += pr.get_val(doc);
                }
            }
            let mut name = String::new();
            for (ord, (n, sum)) in per_ord {
                name.clear();
                hosts.ord_to_str(ord, &mut name)?;
                let e = acc.entry(name.clone()).or_default();
                e.0 += n;
                e.1 += sum;
            }
        }
        Ok(acc
            .into_iter()
            .map(|(h, (n, sum))| (h, SiteIndexStats { docs: n, avg_pagerank: sum / n.max(1) as f64 }))
            .collect())
    }

    /// Dimensione dell'indice in segmenti, per la panoramica.
    pub fn segments(&self) -> usize {
        self.reader.searcher().segment_readers().len()
    }
}
