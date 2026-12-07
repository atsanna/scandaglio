// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Apertura dell'indice: campi, vocabolario e statistiche.

use super::{Engine, Fields, Stats, Vocab};
use crate::text::{self, STEM_LANGS};
use anyhow::{Context, Result};
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, OnceLock};
use tantivy::Index;

impl Engine {
    pub fn open(dir: &Path) -> Result<Self> {
        let index = Index::open_in_dir(dir).context("indice non trovato: lancia prima `index`")?;
        text::register_tokenizers(&index);
        let schema = index.schema();
        let g = |n: &str| schema.get_field(n).with_context(|| format!("campo {n} assente: ricostruisci l'indice"));
        let f = Fields {
            id: g("id")?,
            url: g("url")?,
            url_words: g("url_words")?,
            host: g("host")?,
            host_suffix: g("host_suffix")?,
            lang: g("lang")?,
            title: g("title")?,
            description: g("description")?,
            headings: g("headings")?,
            body: g("body")?,
            anchor: g("anchor")?,
            pagerank: g("pagerank")?,
            date: g("date")?,
            published: g("published")?,
            rich: g("rich")?,
            kind: g("kind")?,
            filetype: g("filetype")?,
            adult: g("adult")?,
            images: g("images")?,
            img_alt: g("img_alt")?,
            og_image: g("og_image")?,
            fetched: g("fetched")?,
            trackers: schema.get_field("trackers").ok(),
        };
        let stems = STEM_LANGS
            .iter()
            .map(|(c, _)| Ok((c.to_string(), g(&text::stem_field_name(c))?)))
            .collect::<Result<Vec<_>>>()?;
        let reader = index.reader()?;
        let searcher = reader.searcher();

        // Il vocabolario (milioni di parole con un milione di pagine) si costruisce
        // in un thread a parte: la ricerca è subito disponibile, i suggerimenti
        // arrivano appena è pronto.
        let vocab: Arc<OnceLock<Vocab>> = Arc::new(OnceLock::new());
        let (cell, s2, fields) = (vocab.clone(), searcher.clone(), [f.body, f.title]);
        std::thread::spawn(move || match build_vocab(&s2, fields) {
            Ok(v) => {
                let _ = cell.set(v);
            }
            Err(e) => tracing::warn!("vocabolario dei suggerimenti: {e}"),
        });
        let mut langs: HashMap<String, u32> = HashMap::new();
        let mut hosts: HashSet<String> = HashSet::new();
        for seg in searcher.segment_readers() {
            let inv = seg.inverted_index(f.lang)?;
            let mut s = inv.terms().stream()?;
            while s.advance() {
                let l = String::from_utf8_lossy(s.key()).to_string();
                *langs.entry(l).or_default() += s.value().doc_freq;
            }
            let inv = seg.inverted_index(f.host)?;
            let mut s = inv.terms().stream()?;
            while s.advance() {
                hosts.insert(String::from_utf8_lossy(s.key()).to_string());
            }
        }
        let mut langs: Vec<(String, u32)> = langs.into_iter().collect();
        langs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        // Pagine con una data di pubblicazione dichiarata.
        let mut dated = 0u64;
        for seg in searcher.segment_readers() {
            let col = seg.fast_fields().i64("published")?.first_or_default_col(0);
            dated += (0..seg.max_doc()).filter(|&d| !seg.is_deleted(d) && col.get_val(d) > 0).count() as u64;
        }
        let offline = offline_stats(&searcher, &f).unwrap_or_else(|e| {
            tracing::warn!("statistiche delle pagine offline: {e}");
            Default::default()
        });
        let stats = Stats { docs: searcher.num_docs(), hosts: hosts.len(), langs, vocabulary: 0, dated, offline };

        let data = dir.parent().unwrap_or(dir).to_path_buf();
        let text_stored = crate::pagetext::text_stored(&schema);
        let archive = crate::pagetext::Archive::new(&data);
        if text_stored {
            tracing::info!("l'indice conserva ancora il testo delle pagine: una ricostruzione completa (scandaglio index) lo lascia solo nell'archivio e libera spazio");
        }
        let mut engine = Engine { data, index, reader, f, stems, vocab, site_stats: OnceLock::new(), stats, boosts: Default::default(), semantic: None, visual: None, quality: None, archive, text_stored };
        // Punteggi di qualità accanto all'indice: senza il file (o spento) la ricerca resta com'era.
        if crate::config::current().quality.enabled {
            match crate::quality::Scores::load(&engine.data) {
                Ok(s) => engine.set_quality(s),
                Err(e) => tracing::warn!("punteggi di qualità non letti: {e:#}"),
            }
        }
        Ok(engine)
    }
}

/// Parole per "Forse cercavi" e per il completamento, con quanti documenti le contengono.
fn build_vocab(searcher: &tantivy::Searcher, fields: [tantivy::schema::Field; 2]) -> Result<Vocab> {
    let mut vocab: HashMap<String, u32> = HashMap::new();
    for field in fields {
        for seg in searcher.segment_readers() {
            let inv = seg.inverted_index(field)?;
            let mut stream = inv.terms().stream()?;
            while stream.advance() {
                let Ok(term) = std::str::from_utf8(stream.key()) else { continue };
                let df = stream.value().doc_freq;
                let len = term.chars().count();
                if df >= 2 && (3..=24).contains(&len) && term.chars().all(char::is_alphabetic) {
                    let e = vocab.entry(term.to_string()).or_default();
                    *e = (*e).max(df);
                }
            }
        }
    }
    let mut vocab_by_len: HashMap<usize, Vec<(String, u32)>> = HashMap::new();
    for (t, df) in &vocab {
        vocab_by_len.entry(t.chars().count()).or_default().push((t.clone(), *df));
    }
    let mut vocab_sorted: Vec<(String, u32)> = vocab.iter().map(|(t, d)| (t.clone(), *d)).collect();
    vocab_sorted.sort();

    let mut by_len: HashMap<usize, Vec<(String, u32)>> = HashMap::new();
    for (t, df) in &vocab {
        by_len.entry(t.chars().count()).or_default().push((t.clone(), *df));
    }
    let mut sorted: Vec<(String, u32)> = vocab.iter().map(|(t, d)| (t.clone(), *d)).collect();
    sorted.sort();
    Ok(Vocab { map: vocab, by_len, sorted })
}

/// Pagine dei pacchetti offline (kind = OFFLINE_KIND): quante, su quanti siti, in
/// quali lingue e quante con la data; per le cifre della home in modalità offline.
fn offline_stats(searcher: &tantivy::Searcher, f: &Fields) -> Result<super::OfflineStats> {
    use tantivy::{DocSet, TERMINATED};
    let term = tantivy::Term::from_field_text(f.kind, super::OFFLINE_KIND);
    let (mut docs, mut dated) = (0u64, 0u64);
    let mut hosts: HashSet<String> = HashSet::new();
    let mut langs: HashMap<u64, u32> = HashMap::new();
    for seg in searcher.segment_readers() {
        let inv = seg.inverted_index(f.kind)?;
        let Some(mut post) = inv.read_postings(&term, tantivy::schema::IndexRecordOption::Basic)? else { continue };
        let ff = seg.fast_fields();
        let host = ff.str("host")?;
        let lang = ff.u64("lang_code")?.first_or_default_col(0);
        let published = ff.i64("published")?.first_or_default_col(0);
        let mut ords: HashSet<u64> = HashSet::new();
        let mut d = post.doc();
        while d != TERMINATED {
            if !seg.is_deleted(d) {
                docs += 1;
                if let Some(h) = &host {
                    if let Some(o) = h.term_ords(d).next() {
                        ords.insert(o);
                    }
                }
                *langs.entry(lang.get_val(d)).or_default() += 1;
                if published.get_val(d) > 0 {
                    dated += 1;
                }
            }
            d = post.advance();
        }
        if let Some(h) = &host {
            let mut buf = String::new();
            for o in ords {
                buf.clear();
                if h.ord_to_str(o, &mut buf)? {
                    hosts.insert(buf.clone());
                }
            }
        }
    }
    let decode = |c: u64| -> String {
        let bytes: Vec<u8> = c.to_be_bytes().into_iter().skip_while(|b| *b == 0).collect();
        String::from_utf8_lossy(&bytes).to_string()
    };
    let mut langs: Vec<(String, u32)> = langs.into_iter().map(|(c, n)| (decode(c), n)).collect();
    langs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    Ok(super::OfflineStats { docs, hosts: hosts.len(), langs, dated })
}
