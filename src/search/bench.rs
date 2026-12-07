// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Misura dei tempi di ricerca su un indice vero, a mano:
//! `SCANDAGLIO_BENCH=/percorso/dei/dati cargo test --release bench_ricerca -- --ignored --nocapture`.
//! Ogni ricerca si ripete più volte; si stampano mediana e 90° percentile.

use super::{Engine, SearchOptions};
use std::time::Instant;

const QUERIES: &[&str] = &[
    "storia di roma", "ricetta pasta al forno", "linux kernel", "previsioni meteo", "calcio serie a",
    "come funziona un motore di ricerca", "elezioni europee", "museo archeologico", "treni orari",
    "università di cagliari", "python tutorial", "energia solare", "covid vaccino", "nuraghe",
    "wikipedia", "comune di sassari", "open source software", "musica classica", "cos'è la fotosintesi",
    "guerra mondiale", "intelligenza artificiale", "vino rosso", "spiaggia sardegna", "bitcoin prezzo",
    "news", "film 2024", "libri da leggere", "ospedale", "rust programming language", "dante alighieri",
];

#[test]
#[ignore]
fn bench_ricerca() {
    let Ok(data) = std::env::var("SCANDAGLIO_BENCH") else { return };
    let e = Engine::open(&std::path::Path::new(&data).join("index")).unwrap();
    let o = SearchOptions { semantic: false, ..Default::default() };
    // Primo giro a vuoto: cache del sistema e dell'indice.
    for q in QUERIES {
        let _ = e.search(q, &o).unwrap();
    }
    let mut times = Vec::new();
    let mut hits = 0usize;
    let rounds = 5;
    for _ in 0..rounds {
        for q in QUERIES {
            let t = Instant::now();
            let r = e.search(q, &o).unwrap();
            times.push(t.elapsed().as_secs_f64() * 1000.0);
            hits += r.hits.len();
        }
    }
    times.sort_by(f64::total_cmp);
    let pct = |p: f64| times[((times.len() - 1) as f64 * p) as usize];
    println!(
        "ricerche: {} · risultati mostrati: {hits} · mediana {:.2} ms · 90° {:.2} ms · massimo {:.2} ms",
        times.len(),
        pct(0.5),
        pct(0.9),
        pct(1.0)
    );
    // Con SCANDAGLIO_BENCH_DUMP: risultati, estratti, domande e risposte in un
    // file, per confrontare due indici (per esempio prima e dopo una modifica).
    if let Ok(path) = std::env::var("SCANDAGLIO_BENCH_DUMP") {
        let mut out = String::new();
        for q in QUERIES.iter().chain(&["come si fa il pane?", "cos'è linux?", "chi era dante alighieri?"]) {
            let r = e.search(q, &o).unwrap();
            for h in &r.hits {
                out.push_str(&format!("{q}\t{}\t{}\t{}\n", h.id, h.title, h.snippet_html));
            }
            for x in &r.questions {
                out.push_str(&format!("{q}\tdomanda\t{}\t{}\n", x.question, x.answer));
            }
            if let Some(f) = &r.featured {
                out.push_str(&format!("{q}\tin evidenza\t{}\n", serde_json::to_string(f).unwrap()));
            }
            if let Some(p) = &r.panel {
                out.push_str(&format!("{q}\tscheda\t{}\n", p.summary));
            }
        }
        for id in e.search("wikipedia", &o).unwrap().hits.iter().map(|h| h.id).take(3) {
            let s = e.similar(id, &o).unwrap().map(|(_, r)| r.hits.iter().map(|h| h.id.to_string()).collect::<Vec<_>>().join(",")).unwrap_or_default();
            let c = e.cached(id).unwrap().map(|c| c.body).unwrap_or_default();
            out.push_str(&format!("simili {id}\t{s}\ncache {id}\t{}\n", c.len()));
        }
        std::fs::write(path, out).unwrap();
    }
    // Copia cache: una pagina alla volta.
    let ids: Vec<u64> = QUERIES.iter().flat_map(|q| e.search(q, &o).unwrap().hits.into_iter().map(|h| h.id)).collect();
    let t = Instant::now();
    for id in &ids {
        let _ = e.cached(*id).unwrap();
    }
    println!("copie cache: {} in {:.2} ms ({:.3} ms l'una)", ids.len(), t.elapsed().as_secs_f64() * 1000.0, t.elapsed().as_secs_f64() * 1000.0 / ids.len().max(1) as f64);
}
