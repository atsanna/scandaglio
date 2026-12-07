// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! "Forse cercavi" e completamento delle parole.

use super::query::{ParsedQuery, OPERATORS};
use super::Engine;
use crate::text::WORDS;
use std::collections::HashMap;

impl Engine {
    /// Parola sconosciuta o rarissima: la più vicina fra quelle frequenti.
    pub(crate) fn closest(&self, tok: &str, df: u32) -> Option<String> {
        let len = tok.chars().count();
        let maxd = if len <= 4 { 1 } else { 2 };
        let first = tok.chars().next()?;
        let tail: String = tok.chars().rev().take(2).collect::<Vec<_>>().into_iter().rev().collect();
        let v = self.vocab()?;
        let mut best: Option<(usize, u32, &str)> = None;
        for l in len.saturating_sub(maxd)..=len + maxd {
            let Some(cands) = v.by_len.get(&l) else { continue };
            for (w, wdf) in cands {
                if *wdf < (df * 10).max(3) {
                    continue;
                }
                if !w.starts_with(first) && !w.ends_with(&tail) {
                    continue;
                }
                let d = strsim::osa_distance(tok, w);
                if d == 0 || d > maxd {
                    continue;
                }
                let better = match best {
                    None => true,
                    Some((bd, bdf, _)) => d < bd || (d == bd && *wdf > bdf),
                };
                if better {
                    best = Some((d, *wdf, w));
                }
            }
        }
        best.map(|(_, _, w)| w.to_string())
    }

    /// "Forse cercavi": sostituisce nella query originale le parole sospette.
    pub(crate) fn suggest(&self, q: &str, pq: &ParsedQuery) -> Option<String> {
        let vocab = self.vocab()?;
        let mut fixes: HashMap<String, String> = HashMap::new();
        for w in pq.groups.iter().flatten() {
            let toks = self.analyze(WORDS, &w.text);
            if let [tok] = toks.as_slice() {
                if tok.chars().count() >= 3 && tok.chars().all(char::is_alphabetic) {
                    let df = vocab.map.get(tok).copied().unwrap_or(0);
                    if df < 3 {
                        if let Some(c) = self.closest(tok, df) {
                            fixes.insert(w.text.to_lowercase(), c);
                        }
                    }
                }
            }
        }
        if fixes.is_empty() {
            return None;
        }
        let out: Vec<String> = q
            .split_whitespace()
            .map(|t| {
                let (prefix, word) = match t.split_once(':') {
                    Some((p, w)) if OPERATORS.contains(&p.to_lowercase().as_str()) => (format!("{p}:"), w),
                    _ => (String::new(), t),
                };
                match fixes.get(&word.to_lowercase()) {
                    Some(c) => format!("{prefix}{c}"),
                    None => t.to_string(),
                }
            })
            .collect();
        Some(out.join(" "))
    }

    /// Completamenti dell'ultima parola digitata, dalle parole più diffuse.
    pub fn complete(&self, q: &str) -> Vec<String> {
        if q.ends_with(char::is_whitespace) || q.trim().is_empty() {
            return vec![];
        }
        let (head, last) = match q.rfind(char::is_whitespace) {
            Some(i) => (&q[..=i], &q[i + 1..]),
            None => ("", q),
        };
        if last.contains(':') || last.starts_with('-') || last.starts_with('"') {
            return vec![];
        }
        let Some(prefix) = self.analyze(WORDS, last).pop() else { return vec![] };
        if prefix.chars().count() < 2 {
            return vec![];
        }
        let Some(v) = self.vocab() else { return vec![] };
        let start = v.sorted.partition_point(|(t, _)| t.as_str() < prefix.as_str());
        let mut cands: Vec<&(String, u32)> = v.sorted[start..]
            .iter()
            .take_while(|(t, _)| t.starts_with(&prefix))
            .filter(|(t, _)| t != &prefix)
            .collect();
        cands.sort_by(|a, b| b.1.cmp(&a.1));
        cands.into_iter().take(8).map(|(t, _)| format!("{head}{t}")).collect()
    }
}
