// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Text quality classifier: each page gets a score from 0 to 5 for the value
//! of its content (0 problematic: spam, broken text, pornography; 1 no value;
//! 2 minimal; 3 basic; 4 good; 5 excellent), as the FineWeb-Edu classifier
//! does, instead of hand-written rules alone.
//!
//! The score comes from a linear head (head.rs) applied to the semantic
//! vectors already computed for semantic search (vectors.bin): no second model
//! pass over the texts, so a few seconds for a million pages. The scores live
//! in data/quality.bin (file.rs), which the engine loads next to the index: no
//! index rebuild, and without the file search stays as it was. They are
//! computed at the end (and at every intermediate save) of `scandaglio vectors`,
//! or with `scandaglio quality`.
//! In ranking they count with weight `search.quality_weight` (factor), relative
//! to the typical page of the same language (quality.per_language_min): the head
//! does not give the same score to the same page in different languages.

pub mod file;
pub mod head;
pub mod train;

pub use file::Scores;

use anyhow::Result;
use std::path::Path;
use std::time::Instant;

/// One score computation at a time.
pub const LOCK: &str = "qualita.lock";

/// Outcome of a computation.
pub struct Summary {
    pub pages: usize,
    pub median: f32,
    pub secs: f64,
    pub histogram: [u64; 5],
}

impl Summary {
    pub fn describe(&self) -> String {
        let h = self.histogram.map(|n| n.to_string()).join(" / ");
        format!("{} pages in {:.1} s, median {:.2}; per band 0-1 / 1-2 / 2-3 / 3-4 / 4-5: {h}", self.pages, self.secs, self.median)
    }
}

/// Computes the scores of all pages that have a semantic vector and saves
/// them in quality.bin. It always redoes everything: reading vectors.bin costs
/// more than the computation itself, and this way a new head applies to all pages.
pub fn build(data: &Path) -> Result<Summary> {
    let _lock = crate::lock::Lock::take(data, LOCK, "quality computation")?;
    let start = Instant::now();
    let head = head::Head::configured(data)?;
    let mut pairs: Vec<(u64, u8)> = Vec::new();
    let n = crate::semantic::vectors::scan(data, |id, v| pairs.push((id, file::encode(head.score(&v)))))?;
    anyhow::ensure!(n > 0, "no semantic vectors: run `scandaglio vectors` first");
    let scores = Scores::from_pairs(pairs, head.fingerprint());
    scores.save(data)?;
    Ok(Summary { pages: scores.len(), median: scores.median, secs: start.elapsed().as_secs_f64(), histogram: scores.histogram() })
}

/// The `scandaglio quality` job: low priority like the vectors.
pub fn run(data: &Path) -> Result<Summary> {
    let cfg = crate::config::current();
    anyhow::ensure!(cfg.quality.enabled, "quality classifier disabled (quality.enabled = false)");
    if cfg.semantic.low_priority {
        crate::semantic::lower_priority();
    }
    build(data)
}

/// Ranking factor for a page with score `score`, relative to the typical page
/// with score `median`: ((1 + score) / (1 + median)) raised to `weight`. The
/// typical page is worth 1, better ones a bit more, worse ones a bit less;
/// pages without a score and weight 0 leave everything as it is.
/// The engine uses the same formula through ratio_byte and factor_table.
#[cfg(test)]
pub fn factor(weight: f32, score: Option<f32>, median: f32) -> f32 {
    match score {
        Some(s) if weight > 0.0 => (weight * log_ratio(s, median)).exp(),
        _ => 1.0,
    }
}

/// ln((1 + score) / (1 + median)): between -1.8 and 1.8.
pub fn log_ratio(score: f32, median: f32) -> f32 {
    ((1.0 + score.clamp(0.0, 5.0)) / (1.0 + median.clamp(0.0, 5.0))).ln()
}

/// Ratio steps in one byte: from -1.8 (0) to +1.8 (252); file::NONE = no score.
const RATIO_STEP: f32 = 70.0;
const RATIO_MIN: f32 = -1.8;

/// The ratio of a page to its typical page, in one byte (for the engine).
pub fn ratio_byte(score: f32, median: f32) -> u8 {
    ((log_ratio(score, median) - RATIO_MIN) * RATIO_STEP).round().clamp(0.0, 252.0) as u8
}

/// The factor of each ratio byte with weight `weight`, so as not to compute a
/// power for every matching document.
pub fn factor_table(weight: f32) -> [f32; 256] {
    std::array::from_fn(|b| if b as u8 == file::NONE || weight <= 0.0 { 1.0 } else { (weight * (b as f32 / RATIO_STEP + RATIO_MIN)).exp() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gentle_factor() {
        assert_eq!(factor(0.4, None, 1.5), 1.0);
        assert_eq!(factor(0.0, Some(5.0), 1.5), 1.0);
        assert!((factor(0.4, Some(1.5), 1.5) - 1.0).abs() < 1e-6);
        let (bad, good, best) = (factor(0.4, Some(0.0), 1.5), factor(0.4, Some(3.0), 1.5), factor(0.4, Some(5.0), 1.5));
        assert!(bad < 1.0 && 1.0 < good && good < best, "{bad} {good} {best}");
        assert!((bad - 0.693).abs() < 0.01 && (best - 1.419).abs() < 0.01, "{bad} {best}");
        // From the ratio byte, the same factor (up to rounding).
        let t = factor_table(0.4);
        assert_eq!(t[file::NONE as usize], 1.0);
        assert!((t[ratio_byte(3.0, 1.5) as usize] - good).abs() < 0.005);
        assert!((t[ratio_byte(1.5, 1.5) as usize] - 1.0).abs() < 0.005);
        assert_eq!(ratio_byte(5.0, 0.0), 251);
        assert_eq!(ratio_byte(0.0, 5.0), 1);
        assert!(factor_table(0.0).iter().all(|f| *f == 1.0));
    }

    #[test]
    fn build_from_vectors() {
        use crate::semantic::embed::DIM;
        use crate::semantic::vectors::{self, Vector};
        let dir = std::env::temp_dir().join(format!("scandaglio-quality-build-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(build(&dir).is_err(), "without vectors there is nothing to compute");
        let mut a = vec![0f32; DIM];
        a[0] = 1.0;
        let v = std::collections::HashMap::from([(1u64, Vector::from_f32(0, &a)), (2u64, Vector::from_f32(0, &a))]);
        vectors::save(&dir, &v).unwrap();
        let s = build(&dir).unwrap();
        assert_eq!(s.pages, 2);
        let back = Scores::load(&dir).unwrap().unwrap();
        let expect = head::Head::builtin().score(&Vector::from_f32(0, &a));
        assert!((back.get(1).unwrap() - expect).abs() <= 0.01);
        assert_eq!(back.head, head::Head::builtin().fingerprint());
        let _ = std::fs::remove_dir_all(dir);
    }
}
