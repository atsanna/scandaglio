//! Ricerca semantica: il modello multilingual-e5-small (in locale, con candle)
//! trasforma pagine e query in vettori che ne rappresentano il significato.
//! I vettori si calcolano a parte (scandaglio vettori), dopo l'indice, a bassa
//! priorità e salvando i progressi: con un milione di pagine la prima volta
//! servono ore, poi solo le pagine nuove o cambiate.

pub mod download;
pub mod embed;
pub mod rerank;
pub mod sites;
pub mod vectors;

use anyhow::{Context, Result};
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};
use tantivy::schema::Value;
use tantivy::{DocAddress, TantivyDocument};
use tracing::info;
use vectors::Vector;

/// Ogni quanto si salvano i vettori calcolati finora (il server li ricarica).
const CHECKPOINT: Duration = Duration::from_secs(20 * 60);

/// Testo da cui si calcola il vettore di una pagina.
pub fn passage(title: &str, body: &str) -> String {
    format!("passage: {title}. {}", body.chars().take(1200).collect::<String>())
}

unsafe extern "C" {
    fn nice(inc: std::ffi::c_int) -> std::ffi::c_int;
}

/// Abbassa la priorità del processo, per non rallentare il resto del computer.
pub fn lower_priority() {
    // SAFETY: nice() cambia solo la priorità di questo processo.
    unsafe {
        nice(19);
    }
}

/// Testo (titolo, corpo) di un documento dell'indice.
fn doc_text(searcher: &tantivy::Searcher, f: &(tantivy::schema::Field, tantivy::schema::Field, tantivy::schema::Field), a: DocAddress) -> Result<(u64, String, String)> {
    let d: TantivyDocument = searcher.doc(a)?;
    let get = |field| d.get_first(field).and_then(|v| v.as_str()).unwrap_or("").to_string();
    Ok((d.get_first(f.0).and_then(|v| v.as_u64()).unwrap_or(0), get(f.1), get(f.2)))
}

/// Carica il modello dei vettori sulla scheda grafica se la configurazione e
/// la variante CUDA lo permettono (con il lotto adatto alla sua memoria),
/// altrimenti sul processore con `cpu_batch` testi per lotto. `what` serve ai messaggi.
pub fn load_embedder(data: &Path, tokens: usize, cpu_batch: usize, what: &str) -> Result<(embed::Embedder, usize)> {
    let plan = crate::gpu::plan(&crate::gpu::detect(), cfg!(feature = "cuda"));
    Ok(match &plan {
        crate::gpu::Plan::Gpu { index, name, batch } => match embed::Embedder::load_on(data, tokens, Some(*index)) {
            Ok(m) => {
                info!("{what} sulla scheda grafica {index}: {name}, lotti da {batch}");
                (m, *batch)
            }
            Err(e) => {
                tracing::warn!("scheda grafica non usabile ({e}): uso il processore");
                (embed::Embedder::load(data, tokens)?, cpu_batch.max(1))
            }
        },
        crate::gpu::Plan::Cpu { why } => {
            info!("{what} sul processore ({why})");
            (embed::Embedder::load(data, tokens)?, cpu_batch.max(1))
        }
    })
}

/// Dopo i vettori: vettori medi dei siti (siti simili) e punteggi di qualità.
fn after_vectors(data: &Path) {
    match sites::build(data, crate::config::current().semantic.similar_min_pages) {
        Ok(n) => info!("siti simili: vettori medi di {n} siti"),
        Err(e) => tracing::warn!("siti simili non calcolati: {e:#}"),
    }
    refresh_quality(data);
}

/// Punteggi di qualità dai vettori salvati (pochi secondi), se accesi.
fn refresh_quality(data: &Path) {
    if crate::config::current().quality.enabled {
        match crate::quality::build(data) {
            Ok(s) => info!("qualità dei testi: {}", s.describe()),
            Err(e) => tracing::warn!("punteggi di qualità non calcolati: {e:#}"),
        }
    }
}

/// Calcola i vettori mancanti o cambiati delle pagine dell'indice e toglie
/// quelli delle pagine non più indicizzate. Restituisce quanti ne ha calcolati.
pub fn compute(data: &Path) -> Result<usize> {
    let cfg = crate::config::current();
    let sc = &cfg.semantic;
    anyhow::ensure!(download::is_present(data), "modello semantico assente: lancia prima `scandaglio modello`");
    let _lock = crate::lock::Lock::take(data, crate::lock::VECTORS, "calcolo dei vettori")?;
    if sc.low_priority {
        lower_priority();
    }
    if sc.threads > 0 {
        let _ = rayon::ThreadPoolBuilder::new().num_threads(sc.threads).build_global();
    }
    let index = tantivy::Index::open_in_dir(data.join("index")).context("indice non trovato: lancia prima `scandaglio index`")?;
    let schema = index.schema();
    let f = (schema.get_field("id")?, schema.get_field("title")?, schema.get_field("body")?);
    let reader = index.reader()?;
    let searcher = reader.searcher();
    let old = vectors::load(data).unwrap_or_default();
    let mut out: HashMap<u64, Vector> = HashMap::with_capacity(searcher.num_docs() as usize);
    let mut todo: Vec<(u64, DocAddress)> = Vec::new();
    for (ord, seg) in searcher.segment_readers().iter().enumerate() {
        for doc in seg.doc_ids_alive() {
            let a = DocAddress::new(ord as u32, doc);
            let (id, title, body) = doc_text(&searcher, &f, a)?;
            let sh = crate::text::simhash(&passage(&title, &body));
            match old.get(&id) {
                Some(v) if v.simhash == sh => {
                    out.insert(id, v.clone());
                }
                _ => todo.push((sh, a)),
            }
        }
    }
    drop(old);
    info!("vettori: {} riusati, {} da calcolare", out.len(), todo.len());
    if todo.is_empty() {
        vectors::save(data, &out)?;
        drop(out);
        after_vectors(data);
        return Ok(0);
    }
    let (model, batch) = load_embedder(data, sc.passage_tokens, sc.batch, "vettori")?;
    let (started, mut saved) = (Instant::now(), Instant::now());
    let mut done = 0usize;
    for chunk in todo.chunks(batch) {
        let mut ids = Vec::with_capacity(chunk.len());
        let mut texts = Vec::with_capacity(chunk.len());
        for (sh, a) in chunk {
            let (id, title, body) = doc_text(&searcher, &f, *a)?;
            ids.push((id, *sh));
            texts.push(passage(&title, &body));
        }
        for ((id, sh), v) in ids.into_iter().zip(model.embed(&texts)?) {
            out.insert(id, Vector::from_f32(sh, &v));
        }
        done += chunk.len();
        if saved.elapsed() >= CHECKPOINT {
            vectors::save(data, &out)?;
            refresh_quality(data);
            saved = Instant::now();
        }
        if done % (batch * 50) < chunk.len() || done == todo.len() {
            let rate = done as f64 / started.elapsed().as_secs_f64().max(0.1);
            let left = (todo.len() - done) as f64 / rate.max(0.001);
            info!("vettori: {done}/{} ({rate:.0} al secondo, fine fra circa {:.0} minuti)", todo.len(), left / 60.0);
        }
    }
    vectors::save(data, &out)?;
    drop(out);
    after_vectors(data);
    Ok(todo.len())
}
