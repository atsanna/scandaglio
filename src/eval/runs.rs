// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Runs saved in data/valutazione/YYYYMMDD-HHMMSS.json: date, compared
//! configurations, measures of each query and averages. The administration reads
//! them for the history and for comparisons.

use super::metrics::Scores;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DIR: &str = "valutazione";

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Run {
    /// Start (Unix seconds).
    pub started: i64,
    pub seconds: f64,
    /// Pages in the index at the time of the test.
    pub docs: u64,
    pub variants: Vec<VariantRun>,
    /// Expected results that are not in the index: (query, expected result).
    #[serde(default)]
    pub missing: Vec<(String, String)>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct VariantRun {
    pub name: String,
    /// Values changed from the configuration in use ("rerank.enabled=true …").
    pub overrides: String,
    pub semantic: bool,
    pub rerank: bool,
    pub rerank_weight: f32,
    /// Mean over the queries with expected results.
    pub avg: Scores,
    /// Queries with expected results (those in the means).
    pub judged: usize,
    /// Queries actually reordered by the reranker.
    pub reranked: usize,
    /// Mean time of a query, in milliseconds.
    pub ms: f64,
    pub queries: Vec<QueryRun>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct QueryRun {
    pub id: String,
    pub text: String,
    pub lang: String,
    pub kind: String,
    /// None: no expected result.
    pub scores: Option<Scores>,
    pub reranked: bool,
    pub ms: f64,
    /// Top results with the grade they got (0 = not expected).
    pub hits: Vec<(String, u8)>,
}

pub fn dir(data: &Path) -> PathBuf {
    data.join(DIR)
}

/// File name of a run (from the local start time).
pub fn file_name(started: i64) -> String {
    let t = chrono::DateTime::from_timestamp(started, 0).unwrap_or_default().with_timezone(&chrono::Local);
    format!("{}.json", t.format("%Y%m%d-%H%M%S"))
}

/// Saves the run and deletes the oldest ones beyond `keep`; returns the path.
pub fn save(data: &Path, run: &Run, keep: usize) -> Result<PathBuf> {
    let d = dir(data);
    std::fs::create_dir_all(&d)?;
    let p = d.join(file_name(run.started));
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(run)?)?;
    std::fs::rename(&tmp, &p).with_context(|| format!("writing {}", p.display()))?;
    for old in list(data).into_iter().skip(keep.max(1)) {
        let _ = std::fs::remove_file(d.join(old));
    }
    Ok(p)
}

/// The run files, newest first.
pub fn list(data: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir(data))
        .map(|it| it.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| is_run_name(n)).collect())
        .unwrap_or_default();
    v.sort_by(|a, b| b.cmp(a));
    v
}

/// "20261206-103000.json": only digits and a dash (no paths from outside).
pub fn is_run_name(n: &str) -> bool {
    n.strip_suffix(".json").is_some_and(|s| s.len() == 15 && s.chars().enumerate().all(|(i, c)| if i == 8 { c == '-' } else { c.is_ascii_digit() }))
}

pub fn load(data: &Path, name: &str) -> Result<Run> {
    anyhow::ensure!(is_run_name(name), "invalid run name");
    let p = dir(data).join(name);
    let bytes = std::fs::read(&p).with_context(|| format!("reading {}", p.display()))?;
    Ok(serde_json::from_slice(&bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_names() {
        assert!(is_run_name("20261206-103000.json"));
        assert!(!is_run_name("../x.json"));
        assert!(!is_run_name("20261206_103000.json"));
        assert!(!is_run_name("20261206-103000.json.tmp"));
    }

    #[test]
    fn save_and_prune() {
        let data = std::env::temp_dir().join(format!("scandaglio-esecuzioni-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let run = |t: i64| Run { started: t, seconds: 1.0, docs: 5, variants: vec![], missing: vec![("it:a".into(), "host a.it".into())] };
        for t in [1_800_000_000, 1_800_000_100, 1_800_000_200] {
            save(&data, &run(t), 2).unwrap();
        }
        let names = list(&data);
        assert_eq!(names.len(), 2);
        assert_eq!(names[0], file_name(1_800_000_200));
        let back = load(&data, &names[1]).unwrap();
        assert_eq!(back.started, 1_800_000_100);
        assert_eq!(back.missing.len(), 1);
        assert!(load(&data, "../segreto.json").is_err());
        std::fs::remove_dir_all(&data).unwrap();
    }
}
