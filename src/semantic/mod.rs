//! Ricerca semantica: il modello multilingual-e5-small (in locale, con candle)
//! trasforma pagine e query in vettori che ne rappresentano il significato.
//! I vettori delle pagine si calcolano all'indicizzazione (riusando quelli delle
//! pagine non cambiate); alla ricerca riordinano i candidati e recuperano
//! pagine pertinenti anche senza le parole esatte.

pub mod download;
pub mod embed;
pub mod vectors;

use anyhow::Result;
use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;
use tracing::info;
use vectors::Vector;

/// Token per pagina: titolo e inizio del testo bastano a coglierne il tema.
const PASSAGE_TOKENS: usize = 128;
const BATCH: usize = 32;

/// Testo da cui si calcola il vettore di una pagina.
pub fn passage(title: &str, body: &str) -> String {
    format!("passage: {title}. {}", body.chars().take(1200).collect::<String>())
}

/// Calcola (o riusa) i vettori delle pagine indicizzate e li salva in data/vectors.bin.
/// `docs`: (id, impronta, titolo, testo).
pub fn index_vectors(data: &Path, docs: &[(u64, u64, &str, &str)]) -> Result<usize> {
    let old = vectors::load(data).unwrap_or_default();
    let mut out: HashMap<u64, Vector> = HashMap::with_capacity(docs.len());
    let mut todo: Vec<&(u64, u64, &str, &str)> = Vec::new();
    for d in docs {
        match old.get(&d.0) {
            Some(v) if v.simhash == d.1 => {
                out.insert(d.0, v.clone());
            }
            _ => todo.push(d),
        }
    }
    info!("vettori: {} riusati, {} da calcolare", out.len(), todo.len());
    if !todo.is_empty() {
        let started = Instant::now();
        let model = embed::Embedder::load(data, PASSAGE_TOKENS)?;
        for (i, chunk) in todo.chunks(BATCH).enumerate() {
            let texts: Vec<String> = chunk.iter().map(|d| passage(d.2, d.3)).collect();
            for (d, v) in chunk.iter().zip(model.embed(&texts)?) {
                out.insert(d.0, Vector::from_f32(d.1, &v));
            }
            if (i + 1) % 20 == 0 {
                let done = (i + 1) * BATCH;
                let rate = done as f64 / started.elapsed().as_secs_f64().max(0.1);
                info!("vettori: {done}/{} ({rate:.0} al secondo)", todo.len());
            }
        }
    }
    vectors::save(data, &out)?;
    Ok(todo.len())
}
