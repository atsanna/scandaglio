//! Grafo dei link fra le pagine archiviate: PageRank e testo dei link in arrivo.

use super::docs::Doc;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};

/// Testi dei link che non dicono nulla della pagina di destinazione.
const GENERIC_ANCHORS: &[&str] = &[
    "qui", "clicca qui", "here", "click here", "leggi", "leggi tutto", "leggi di più",
    "read more", "more", "continua", "link", "this", "questo", "home", "next", "previous",
    "avanti", "indietro", "»", "«", "...", "…",
];

pub(crate) struct LinkGraph {
    pub(crate) edges: Vec<(usize, usize)>,
    /// Per ogni pagina, i testi dei link che la citano (e se vengono da un altro sito).
    pub(crate) anchors: Vec<Vec<(bool, String)>>,
}

/// Legge i link fra pagine archiviate (id dell'archivio → indice in `docs`).
pub(crate) fn link_graph(conn: &Connection, docs: &[Doc], id_to_idx: &HashMap<i64, usize>) -> Result<LinkGraph> {
    let mut edges: HashSet<(usize, usize)> = HashSet::new();
    let mut anchors: Vec<Vec<(bool, String)>> = vec![Vec::new(); docs.len()];
    let mut st = conn.prepare("SELECT src, dst, anchor FROM links")?;
    let mut rows = st.query([])?;
    while let Some(r) = rows.next()? {
        let (src, dst): (i64, i64) = (r.get(0)?, r.get(1)?);
        let (Some(&s), Some(&t)) = (id_to_idx.get(&src), id_to_idx.get(&dst)) else { continue };
        if s == t {
            continue;
        }
        edges.insert((s, t));
        let anchor: String = r.get(2)?;
        let a = anchor.trim();
        if !a.is_empty() && !GENERIC_ANCHORS.contains(&a.to_lowercase().as_str()) {
            anchors[t].push((docs[s].host != docs[t].host, a.to_string()));
        }
    }
    // Archi in ordine fisso: le somme del PageRank non cambiano da una volta all'altra.
    let mut edges: Vec<(usize, usize)> = edges.into_iter().collect();
    edges.sort_unstable();
    Ok(LinkGraph { edges, anchors })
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

pub(crate) fn pagerank(n: usize, edges: &[(usize, usize)], iterations: usize) -> Vec<f64> {
    if n == 0 {
        return vec![];
    }
    let d = 0.85;
    let mut outdeg = vec![0u32; n];
    for &(s, _) in edges {
        outdeg[s] += 1;
    }
    let mut pr = vec![1.0 / n as f64; n];
    for _ in 0..iterations {
        let mut next = vec![0.0; n];
        let dangling: f64 = (0..n).filter(|&i| outdeg[i] == 0).map(|i| pr[i]).sum();
        for &(s, t) in edges {
            next[t] += pr[s] / outdeg[s] as f64;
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
