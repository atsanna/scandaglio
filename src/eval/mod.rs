// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Insieme di prova per l'ordinamento: un centinaio di ricerche con i risultati
//! attesi (judgments), le misure di qualità (metrics), le configurazioni da
//! confrontare (variant), l'esecuzione sul motore (runner) e le esecuzioni
//! salvate per la cronologia dell'amministrazione (runs).
//!
//!   scandaglio valuta                         le configurazioni di eval.variants
//!   scandaglio valuta --variante "r: rerank.enabled=true"
//!   scandaglio valuta --verifica              solo: i risultati attesi sono nell'indice?
//!   scandaglio valuta --profilo notizie       con un profilo di ordinamento

pub mod judgments;
pub mod metrics;
pub mod pattern;
mod report;
pub mod runner;
pub mod runs;
pub mod variant;

use anyhow::Result;
use std::path::Path;

/// Scelte del comando `valuta`.
#[derive(Default)]
pub struct Options {
    /// Un pezzo di testo per provare solo alcune ricerche.
    pub only: Option<String>,
    /// Salva l'esecuzione in data/valutazione/.
    pub save: bool,
    /// Controlla solo che i risultati attesi siano nell'indice.
    pub check_only: bool,
    /// Profilo di ordinamento applicato a tutte le configurazioni.
    pub profile: Option<String>,
}

/// Il comando `valuta`: `specs` le configurazioni (vuoto = eval.variants).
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
    anyhow::ensure!(!queries.is_empty(), "nessuna ricerca da provare");
    tracing::info!("{} ricerche da {}", queries.len(), judgments::path(data).display());
    let engine = runner::open_engine(data)?;
    if check_only {
        let missing = runner::missing(&engine, &queries)?;
        let total: usize = queries.iter().map(|q| q.expected.len()).sum();
        println!("{} risultati attesi su {total} sono nell'indice", total - missing.len());
        for (q, e) in &missing {
            println!("  manca  {q}: {e}");
        }
        return Ok(());
    }
    let run = runner::run(&engine, &queries, &variants, config_text, profile.as_ref(), &|m| tracing::info!("{m}"))?;
    report::print(&run);
    if save {
        let p = runs::save(data, &run, cfg.eval.keep_runs)?;
        println!("\nsalvata in {}", p.display());
    }
    Ok(())
}
