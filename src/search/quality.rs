// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Text quality scores in the engine (data/quality.bin). On open, the typical
//! page (the median) of each language in the index is computed, then for each
//! segment one byte per document with the ratio between its score and the
//! typical one of its language: ranking reads it like a fast field, without
//! looking up the id, and turns it into a factor through a table.

use super::Engine;
use crate::quality::file::{decode, Scores, NONE};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use tantivy::index::SegmentId;
use tantivy::{DocAddress, DocId, Searcher, SegmentReader};

pub(crate) struct QualityIndex {
    scores: Scores,
    /// Median of each language (lang_code code) with enough pages.
    medians: HashMap<u64, f32>,
    /// Ratio byte of each document, per segment.
    by_segment: Mutex<HashMap<SegmentId, Arc<Vec<u8>>>>,
}

/// Median of a histogram of score bytes.
fn median_of(hist: &[u64; 256]) -> Option<f32> {
    let n: u64 = hist.iter().sum();
    let mut seen = 0;
    for (b, c) in hist.iter().enumerate() {
        seen += c;
        if n > 0 && seen * 2 > n {
            return decode(b as u8);
        }
    }
    None
}

impl QualityIndex {
    /// `min_pages`: scored pages needed for a language to get its own median (0 = one for all).
    pub(crate) fn new(scores: Scores, searcher: &Searcher, min_pages: usize) -> Self {
        let mut hist: HashMap<u64, [u64; 256]> = HashMap::new();
        if min_pages > 0 {
            for seg in searcher.segment_readers() {
                let (Ok(ids), Ok(langs)) = (seg.fast_fields().u64("id"), seg.fast_fields().u64("lang_code")) else { continue };
                let (ids, langs) = (ids.first_or_default_col(0), langs.first_or_default_col(0));
                for d in seg.doc_ids_alive() {
                    let b = scores.byte(ids.get_val(d));
                    if b != NONE {
                        hist.entry(langs.get_val(d)).or_insert([0; 256])[b as usize] += 1;
                    }
                }
            }
        }
        let medians = hist
            .iter()
            .filter(|(_, h)| h.iter().sum::<u64>() >= min_pages as u64)
            .filter_map(|(l, h)| Some((*l, median_of(h)?)))
            .collect();
        let q = QualityIndex { scores, medians, by_segment: Mutex::new(HashMap::new()) };
        for seg in searcher.segment_readers() {
            q.segment(seg);
        }
        q
    }

    /// The bytes of a segment's documents (prepared on first request).
    fn segment(&self, seg: &SegmentReader) -> Arc<Vec<u8>> {
        if let Some(v) = self.by_segment.lock().unwrap().get(&seg.segment_id()) {
            return v.clone();
        }
        let ids = seg.fast_fields().u64("id").ok().map(|c| c.first_or_default_col(0));
        let langs = seg.fast_fields().u64("lang_code").ok().map(|c| c.first_or_default_col(0));
        let bytes: Vec<u8> = (0..seg.max_doc() as DocId)
            .map(|d| {
                let Some(score) = ids.as_ref().and_then(|c| self.scores.get(c.get_val(d))) else { return NONE };
                let median = langs.as_ref().and_then(|c| self.medians.get(&c.get_val(d))).copied().unwrap_or(self.scores.median);
                crate::quality::ratio_byte(score, median)
            })
            .collect();
        let v = Arc::new(bytes);
        self.by_segment.lock().unwrap().insert(seg.segment_id(), v.clone());
        v
    }
}

impl Engine {
    /// Quality scores (None: file missing, classifier disabled or empty).
    pub(crate) fn set_quality(&mut self, scores: Option<Scores>) {
        let searcher = self.reader.searcher();
        let min = crate::config::current().quality.per_language_min;
        self.quality = scores.filter(|s| !s.is_empty()).map(|s| QualityIndex::new(s, &searcher, min));
    }

    /// Ratio bytes of the segments of `searcher`, for ranking.
    pub(crate) fn quality_segments(&self, searcher: &Searcher) -> Option<HashMap<SegmentId, Arc<Vec<u8>>>> {
        let q = self.quality.as_ref()?;
        Some(searcher.segment_readers().iter().map(|seg| (seg.segment_id(), q.segment(seg))).collect())
    }

    /// Multiplies the scores of `top` by the quality factor (search.quality_weight).
    /// Needed after the fusion with semantic search, which only looks at
    /// positions: without it, the factor would apply only to the keyword ranking
    /// and not to the pages added as related.
    pub(crate) fn apply_quality(&self, searcher: &Searcher, top: &mut [(f32, DocAddress)]) {
        let weight = crate::config::current().search.quality_weight;
        let Some(q) = self.quality.as_ref().filter(|_| weight > 0.0) else { return };
        let table = crate::quality::factor_table(weight);
        for (score, a) in top.iter_mut() {
            let bytes = q.segment(searcher.segment_reader(a.segment_ord));
            *score *= bytes.get(a.doc_id as usize).map_or(1.0, |b| table[*b as usize]);
        }
    }

    /// Score of a page, if computed.
    pub fn quality_of(&self, id: u64) -> Option<f32> {
        self.quality.as_ref().and_then(|q| q.scores.get(id))
    }

    /// Scored pages, median and pages per band (0-1 … 4-5), if there are scores.
    pub fn quality_stats(&self) -> Option<(usize, f32, [u64; 5])> {
        self.quality.as_ref().map(|q| (q.scores.len(), q.scores.median, q.scores.histogram()))
    }

    /// Median score of a language, if it has its own.
    pub fn quality_median(&self, lang: &str) -> Option<f32> {
        self.quality.as_ref().and_then(|q| q.medians.get(&crate::text::lang_code(lang)).copied())
    }
}

#[cfg(test)]
mod tests {
    use super::median_of;
    use crate::quality::file::{encode, Scores};
    use crate::search::{Engine, SearchOptions};

    #[test]
    fn median_from_histogram() {
        let mut h = [0u64; 256];
        assert_eq!(median_of(&h), None);
        h[encode(1.0) as usize] = 3;
        h[encode(4.0) as usize] = 2;
        assert_eq!(median_of(&h), Some(1.0));
    }

    /// From the store to ranking: without scores the page with more searched
    /// words wins, with scores the one judged better.
    #[test]
    fn quality_changes_the_order() {
        let dir = std::env::temp_dir().join(format!("scandaglio-quality-search-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let c = crate::store::open(&dir.join("crawl.db")).unwrap();
        let filler = |seed: &str| (0..120).map(|i| format!("{seed}{i}")).collect::<Vec<_>>().join(" ");
        let a = format!("gatto gatto gatto {}", filler("alfa"));
        let b = format!("gatto gatto {}", filler("beta"));
        for (id, host, body) in [(1, "a.it", &a), (2, "b.it", &b)] {
            let url = format!("https://{host}/pagina");
            c.execute("INSERT INTO urls(id, url, host, depth, status) VALUES (?1, ?2, ?3, 0, 2)", rusqlite::params![id, url, host]).unwrap();
            c.execute(
                "INSERT INTO pages(url_id, final_url, title, description, headings, body, lang, simhash, http_status, fetched_at) VALUES (?1, ?2, 'Pagina', '', '', ?3, 'it', ?4, 200, 0)",
                rusqlite::params![id, url, body, crate::text::simhash(body) as i64],
            )
            .unwrap();
        }
        drop(c);
        crate::index::build(&dir).unwrap();
        let first = |e: &Engine| e.search("gatto", &SearchOptions { semantic: false, ..Default::default() }).unwrap().hits[0].id;
        // Without quality.bin search works as before.
        let mut e = Engine::open(&dir.join("index")).unwrap();
        assert!(e.quality_stats().is_none());
        assert_eq!(first(&e), 1);
        e.set_quality(Some(Scores::from_pairs(vec![(1, encode(0.5)), (2, encode(4.5))], 0)));
        // The weight is off by default: here it is enabled only for this thread.
        let mut cfg = crate::config::current().as_ref().clone();
        cfg.search.quality_weight = 0.4;
        let _scope = crate::config::scoped(std::sync::Arc::new(cfg));
        assert_eq!(e.quality_of(2), Some(4.5));
        assert_eq!(first(&e), 2);
        // Only two pages: too few for Italian to have its own median.
        assert_eq!(e.quality_median("it"), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
