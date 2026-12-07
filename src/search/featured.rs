// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Snippet in evidenza: per le domande ("chi è…", "how does…"), la frase dei
//! primi risultati che contiene più parole della domanda.

use super::{Engine, STOPWORDS};
use crate::web::esc;
use serde::Serialize;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Serialize, Clone, Debug)]
pub struct Featured {
    /// HTML sicuro: testo escapato con le parole della domanda in <b>.
    pub html: String,
    pub url: String,
    pub title: String,
    pub host: String,
}

/// Parole con cui comincia una domanda.
const STARTERS: &[&str] = &[
    "chi", "cosa", "cos", "che", "come", "quando", "dove", "perché", "perche", "quanto", "quanti", "quanta",
    "quale", "quali", "what", "who", "how", "why", "when", "where", "which", "qui", "quoi", "comment",
    "pourquoi", "quand", "où", "wer", "was", "wie", "warum", "wann", "wo", "qué", "quién", "cómo", "cuándo", "dónde",
];

/// Parole della domanda che non aiutano a trovare la risposta.
const IGNORED: &[&str] = &["define", "is", "are", "does", "do", "è", "e", "sono", "significa", "significato", "porque", "quel", "quelle"];

pub fn is_question(q: &str) -> bool {
    let first = q.split_whitespace().next().unwrap_or("").to_lowercase();
    let first = first.split(['\'', '’']).next().unwrap_or("");
    q.trim_end().ends_with('?') || STARTERS.contains(&first) || first.starts_with("define:")
}

/// Le parole che contano della domanda, in forma corta per tollerare le flessioni.
fn content_terms(e: &Engine, words: &[String]) -> Vec<String> {
    let mut v: Vec<String> = Vec::new();
    for w in words {
        for t in e.tokens(w) {
            let skip = STARTERS.contains(&t.as_str()) || IGNORED.contains(&t.as_str()) || STOPWORDS.contains(&t.as_str());
            if t.chars().count() >= 3 && !skip {
                let stem: String = t.chars().take(6).collect();
                if !v.contains(&stem) {
                    v.push(stem);
                }
            }
        }
    }
    v
}

fn sentences(body: &str) -> Vec<&str> {
    body.lines().flat_map(|l| l.split_sentence_bounds()).map(str::trim).filter(|s| !s.is_empty()).collect()
}

impl Engine {
    /// `docs`: (testo, url, titolo, sito) dei primi risultati, in ordine.
    pub(crate) fn featured(&self, words: &[String], docs: &[(String, String, String, String)]) -> Option<Featured> {
        let terms = content_terms(self, words);
        if terms.is_empty() {
            return None;
        }
        let mut best: Option<(f32, usize, usize)> = None; // punteggio, documento, frase
        let mut all: Vec<Vec<&str>> = Vec::new();
        for (d, (body, ..)) in docs.iter().enumerate() {
            let sents = sentences(body);
            for (i, s) in sents.iter().enumerate().take(400) {
                let len = s.chars().count();
                if !(50..=360).contains(&len) {
                    continue;
                }
                let toks: Vec<String> = self.tokens(s).into_iter().map(|t| t.chars().take(6).collect()).collect();
                let hit = terms.iter().filter(|t| toks.contains(t)).count();
                let cover = hit as f32 / terms.len() as f32;
                if cover < 0.6 {
                    continue;
                }
                let score = cover * (1.0 - 0.15 * d as f32) * (1.0 - (i as f32 / 400.0) * 0.3);
                if best.is_none_or(|b| score > b.0) {
                    best = Some((score, d, i));
                }
            }
            all.push(sents);
        }
        let (_, d, i) = best?;
        let mut text = all[d][i].to_string();
        if text.chars().count() < 160 {
            if let Some(next) = all[d].get(i + 1) {
                text = format!("{text} {next}");
            }
        }
        let html: String = text
            .split_word_bounds()
            .map(|w| {
                let short: String = self.tokens(w).first().map(|t| t.chars().take(6).collect()).unwrap_or_default();
                if !short.is_empty() && terms.contains(&short) { format!("<b>{}</b>", esc(w)) } else { esc(w) }
            })
            .collect();
        let (_, url, title, host) = docs[d].clone();
        Some(Featured { html, url, title, host })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domande() {
        assert!(is_question("chi è il presidente della repubblica"));
        assert!(is_question("cos'è il PageRank"));
        assert!(is_question("how does photosynthesis work"));
        assert!(is_question("rust è veloce?"));
        assert!(!is_question("storia di roma"));
        assert!(is_question("define:entropia"));
    }
}
