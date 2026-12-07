// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Esecuzione della valutazione: ogni ricerca di prova passa dal motore come
//! dal server pubblico (pesi dei siti, SafeSearch, semantica e reranker secondo
//! la configurazione), una volta per ogni configurazione da confrontare.
//! L'indice si apre solo in lettura.

use super::judgments::Query;
use super::metrics::{self, Scores, DEPTH};
use super::pattern::Kind;
use super::runs::{QueryRun, Run, VariantRun};
use super::variant::Variant;
use crate::profiles::{Active, Profile};
use crate::search::{Boosts, Engine, SearchOptions, Semantic};
use std::sync::Arc;
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;

/// Pagine di un sito lette al massimo per cercare un indirizzo atteso.
const SITE_SCAN: usize = 50_000;

/// Il motore sull'indice della cartella dei dati, con vettori e pesi dei siti.
pub fn open_engine(data: &Path) -> Result<Engine> {
    let mut engine = Engine::open(&data.join("index"))?;
    engine.set_semantic(Semantic::load(data));
    engine.set_boosts(Boosts::load(data).unwrap_or_default());
    Ok(engine)
}

/// I risultati attesi che non sono nell'indice: (ricerca, risultato atteso).
pub fn missing(engine: &Engine, queries: &[Query]) -> Result<Vec<(String, String)>> {
    // Per sito: quante pagine (per i siti interi) e quali indirizzi (per gli altri).
    let mut counts: HashMap<String, usize> = HashMap::new();
    let mut urls: HashMap<String, Vec<String>> = HashMap::new();
    let mut out = Vec::new();
    for q in queries {
        for e in &q.expected {
            let host = e.host();
            let found = if e.kind == Kind::Host {
                if !counts.contains_key(&host) {
                    counts.insert(host.clone(), engine.site_urls(&host, 1)?.0);
                }
                counts[&host] > 0
            } else {
                if !urls.contains_key(&host) {
                    urls.insert(host.clone(), engine.site_urls(&host, SITE_SCAN)?.1);
                }
                urls[&host].iter().any(|u| e.matches(u))
            };
            if !found {
                out.push((q.id(), e.describe()));
            }
        }
    }
    Ok(out)
}

/// Una configurazione su tutte le ricerche. `cfg` deve essere già quella in uso;
/// `profile`, se c'è, è il profilo di ordinamento già preparato su `cfg`.
fn run_variant(engine: &Engine, v: &Variant, cfg: &crate::config::Config, profile: Option<Arc<Active>>, queries: &[Query], progress: &dyn Fn(&str)) -> Result<VariantRun> {
    engine.warm_up();
    let mut out = Vec::with_capacity(queries.len());
    for (i, q) in queries.iter().enumerate() {
        let opts = SearchOptions { per_page: DEPTH, ui_lang: Some(q.lang.clone()), semantic: cfg.semantic.enabled, profile: profile.clone(), ..Default::default() };
        let started = Instant::now();
        let r = engine.search(&q.text, &opts).with_context(|| format!("ricerca «{}»", q.text))?;
        let ms = started.elapsed().as_secs_f64() * 1000.0;
        let urls: Vec<String> = r.hits.iter().take(DEPTH).map(|h| h.url.clone()).collect();
        let got = metrics::grades(&urls, &q.expected);
        let wanted: Vec<u8> = q.expected.iter().map(|e| e.grade).collect();
        out.push(QueryRun {
            id: q.id(),
            text: q.text.clone(),
            lang: q.lang.clone(),
            kind: q.kind.key().to_string(),
            scores: metrics::score(&got, &wanted),
            reranked: r.reranked,
            ms,
            hits: urls.into_iter().zip(got).collect(),
        });
        if (i + 1) % 20 == 0 {
            progress(&format!("{}: {} ricerche di {}", v.name, i + 1, queries.len()));
        }
    }
    let judged: Vec<&Scores> = out.iter().filter_map(|q| q.scores.as_ref()).collect();
    // Con un profilo: nel nome e nei valori, per distinguerla nella cronologia.
    let (name, overrides) = match &profile {
        Some(p) => (format!("{} · profilo {}", v.name, p.key()), format!("profilo={} {}", p.key(), v.describe()).trim().to_string()),
        None => (v.name.clone(), v.describe()),
    };
    Ok(VariantRun {
        name,
        overrides,
        semantic: cfg.semantic.enabled && engine.semantic_vectors() > 0,
        rerank: cfg.rerank.enabled,
        rerank_weight: cfg.rerank.weight,
        avg: Scores::mean(judged.iter().copied()),
        judged: judged.len(),
        reranked: out.iter().filter(|q| q.reranked).count(),
        ms: out.iter().map(|q| q.ms).sum::<f64>() / out.len().max(1) as f64,
        queries: out,
    })
}

/// Tutte le configurazioni su tutte le ricerche. `config_text` è il file di
/// configurazione in uso, a cui ogni variante cambia solo i suoi valori.
pub fn run(engine: &Engine, queries: &[Query], variants: &[Variant], config_text: &str, profile: Option<&Profile>, progress: &dyn Fn(&str)) -> Result<Run> {
    let started = chrono::Utc::now().timestamp();
    let clock = Instant::now();
    let original = crate::config::current();
    let missing = missing(engine, queries)?;
    let mut out = Vec::with_capacity(variants.len());
    for v in variants {
        let cfg = v.config(config_text, &original).with_context(|| format!("configurazione «{}»", v.name))?;
        let active = match profile {
            Some(p) => Some(Arc::new(Active::new(Arc::new(p.clone()), &cfg).with_context(|| format!("profilo «{}» con «{}»", p.key, v.name))?)),
            None => None,
        };
        crate::config::set_current(cfg.clone());
        let r = run_variant(engine, v, &cfg, active, queries, progress);
        crate::config::set_current((*original).clone());
        out.push(r?);
    }
    Ok(Run { started, seconds: clock.elapsed().as_secs_f64(), docs: engine.stats().docs, variants: out, missing })
}
