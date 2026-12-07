// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Test set for ranking: about a hundred queries with their expected results
//! (judgments), the quality measures (metrics), the configurations to compare
//! (variant), the run on the engine (runner) and the runs saved for the
//! administration history (runs).
//!
//!   scandaglio evaluate                         the configurations in eval.variants
//!   scandaglio evaluate --variant "r: rerank.enabled=true"
//!   scandaglio evaluate --check              only: are the expected results in the index?
//!   scandaglio evaluate --profile notizie       with a ranking profile

pub mod judgments;
pub mod metrics;
pub mod pattern;
mod report;
pub mod runner;
pub mod runs;
pub mod variant;

use anyhow::Result;
use std::path::Path;

/// Options of the `valuta` command.
#[derive(Default)]
pub struct Options {
    /// A piece of text to try only some of the queries.
    pub only: Option<String>,
    /// Saves the run in data/valutazione/.
    pub save: bool,
    /// Only checks that the expected results are in the index.
    pub check_only: bool,
    /// Ranking profile applied to all configurations.
    pub profile: Option<String>,
}

/// The `valuta` command: `specs` are the configurations (empty = eval.variants).
pub fn command(data: &Path, config_text: &str, specs: &[String], o: &Options) -> Result<()> {
    let (only, save, check_only) = (o.only.as_deref(), o.save, o.check_only);
    let cfg = crate::config::current();
    let variants = variant::parse_all(if specs.is_empty() { &cfg.eval.variants } else { specs })?;
    let profile = o.profile.as_deref().map(|k| crate::profiles::store::find(data, k)).transpose()?;
    if save {
        judgments::ensure(data)?;
    }
    let mut queries = judgments::load(data)?;
    if let Some(o) = only.map(str::to_lowercase) {
        queries.retain(|q| q.text.to_lowercase().contains(&o));
    }
    anyhow::ensure!(!queries.is_empty(), "no queries to try");
    tracing::info!("{} queries from {}", queries.len(), judgments::path(data).display());
    let engine = runner::open_engine(data)?;
    if check_only {
        let missing = runner::missing(&engine, &queries)?;
        let total: usize = queries.iter().map(|q| q.expected.len()).sum();
        println!("{} of {total} expected results are in the index", total - missing.len());
        for (q, e) in &missing {
            println!("  missing  {q}: {e}");
        }
        return Ok(());
    }
    let run = runner::run(&engine, &queries, &variants, config_text, profile.as_ref(), &|m| tracing::info!("{m}"))?;
    report::print(&run);
    if save {
        let p = runs::save(data, &run, cfg.eval.keep_runs)?;
        println!("\nsaved in {}", p.display());
    }
    Ok(())
}
