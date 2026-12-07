// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Grafo dei link fra le pagine archiviate: PageRank e testo dei link in arrivo.

use super::docs::Catalog;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::HashSet;

/// Testi dei link che non dicono nulla della pagina di destinazione.
const GENERIC_ANCHORS: &[&str] = &[
    "qui", "clicca qui", "here", "click here", "leggi", "leggi tutto", "leggi di più",
    "read more", "more", "continua", "link", "this", "questo", "home", "next", "previous",
    "avanti", "indietro", "»", "«", "...", "…",
];

/// Archi fra pagine distinte (sorgente, destinazione), in ordine fisso e senza
/// ripetizioni: le somme del PageRank non cambiano da una volta all'altra.
pub(crate) fn edges(conn: &Connection, cat: &Catalog) -> Result<Vec<(u32, u32)>> {
    let mut edges: Vec<(u32, u32)> = Vec::new();
    let mut st = conn.prepare("SELECT src, dst FROM links")?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let (src, dst): (i64, i64) = (r.get(0)?, r.get(1)?);
        if let (Some(&s), Some(&t)) = (cat.id_to_idx.get(&src), cat.id_to_idx.get(&dst)) {
            if s != t {
                edges.push((s, t));
            }
        }
    }
    edges.sort_unstable();
    edges.dedup();
    Ok(edges)
}

/// Testi dei link che citano la pagina `idx` (e se vengono da un altro sito).
pub(crate) fn anchors_for(conn: &Connection, cat: &Catalog, idx: u32) -> Result<Vec<(bool, String)>> {
    let mut st = conn.prepare_cached("SELECT src, anchor FROM links WHERE dst = ?1")?;
    let mut out = Vec::new();
    let me = &cat.metas[idx as usize];
    let ids = std::iter::once(me.id).chain(cat.aliases.get(&idx).into_iter().flatten().copied());
    for id in ids {
        let mut rows = st.query([id])?;
        while let Some(r) = rows.next()? {
            let Some(&s) = cat.id_to_idx.get(&r.get::<_, i64>(0)?) else { continue };
            let anchor: String = r.get(1)?;
            let a = anchor.trim();
            if s != idx && !a.is_empty() && !GENERIC_ANCHORS.contains(&a.to_lowercase().as_str()) {
                out.push((cat.metas[s as usize].host != me.host, a.to_string()));
            }
        }
    }
    Ok(out)
}

/// Testo dei link in arrivo: prima quelli da altri siti, senza ripetizioni.
pub(crate) fn anchor_text(mut anchors: Vec<(bool, String)>) -> String {
    anchors.sort_by_key(|(external, _)| !*external);
    let mut seen = HashSet::new();
    let mut out = String::new();
    for (_, t) in anchors {
        if out.len() > 3000 {
            break;
        }
        if seen.insert(t.to_lowercase()) {
            out.push_str(&t);
            out.push_str(" | ");
        }
    }
    out
}

pub(crate) fn pagerank(n: usize, edges: &[(u32, u32)], iterations: usize) -> Vec<f64> {
    if n == 0 {
        return vec![];
    }
    let d = 0.85;
    let mut outdeg = vec![0u32; n];
    for &(s, _) in edges {
        outdeg[s as usize] += 1;
    }
    let mut pr = vec![1.0 / n as f64; n];
    for _ in 0..iterations {
        let mut next = vec![0.0; n];
        let dangling: f64 = (0..n).filter(|&i| outdeg[i] == 0).map(|i| pr[i]).sum();
        for &(s, t) in edges {
            next[t as usize] += pr[s as usize] / outdeg[s as usize] as f64;
        }
        let base = (1.0 - d) / n as f64 + d * dangling / n as f64;
        for v in next.iter_mut() {
            *v = base + d * *v;
        }
        pr = next;
    }
    pr
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pagerank_stella() {
        // Tre pagine puntano alla 0: la 0 deve avere il PageRank più alto.
        let pr = pagerank(4, &[(1, 0), (2, 0), (3, 0), (0, 1)], 50);
        assert!(pr[0] > pr[1] && pr[1] > pr[2]);
        assert!((pr.iter().sum::<f64>() - 1.0).abs() < 1e-6);
    }
}
