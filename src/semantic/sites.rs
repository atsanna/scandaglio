// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Similar sites: for each site with enough pages, the mean of the semantic
//! vectors of its pages (data/sites.bin). Two sites are similar if their mean
//! vectors are close: same topic, even in different languages.
//! Before comparing, the mean vector of all pages is subtracted: the model's
//! vectors all resemble each other a bit, and without this correction sites
//! with all kinds of content (collections, platforms) would look similar to
//! everything.

use super::embed::DIM;
use super::vectors::{self, Vector};
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

pub const FILE: &str = "sites.bin";
const MAGIC: &[u8; 4] = b"SCS1";

pub struct SiteVectors {
    hosts: Vec<String>,
    vecs: Vec<Vector>,
    index: HashMap<String, usize>,
}

/// The "registrable" domain (esempio.it for blog.esempio.it): sites of the same
/// domain are not suggested as similar to each other.
fn root(host: &str) -> String {
    let h = host.trim_start_matches("www.");
    let parts: Vec<&str> = h.split('.').collect();
    let n = if parts.len() >= 3 && parts[parts.len() - 2].len() <= 3 && parts[parts.len() - 1].len() == 2 { 3 } else { 2 };
    parts[parts.len().saturating_sub(n)..].join(".")
}

/// Computes the mean site vectors from the page vectors and the index.
pub fn build(data: &Path, min_pages: usize) -> Result<usize> {
    let pages = vectors::load(data)?;
    // Mean vector of all pages, to subtract from each site mean.
    let mut global = vec![0f32; DIM];
    for v in pages.values() {
        for (g, x) in global.iter_mut().zip(v.to_f32()) {
            *g += x;
        }
    }
    let total = pages.len().max(1) as f32;
    global.iter_mut().for_each(|g| *g /= total);
    let index = tantivy::Index::open_in_dir(data.join("index")).context("index not found")?;
    let reader = index.reader()?;
    let searcher = reader.searcher();
    let mut acc: HashMap<String, (Vec<f32>, usize)> = HashMap::new();
    for seg in searcher.segment_readers() {
        let ids = seg.fast_fields().u64("id")?;
        let Some(hosts) = seg.fast_fields().str("host")? else { continue };
        let mut name = String::new();
        for doc in seg.doc_ids_alive() {
            let (Some(id), Some(ord)) = (ids.first(doc), hosts.ords().first(doc)) else { continue };
            let Some(v) = pages.get(&id) else { continue };
            name.clear();
            hosts.ord_to_str(ord, &mut name)?;
            let e = acc.entry(name.clone()).or_insert_with(|| (vec![0.0; DIM], 0));
            for (s, x) in e.0.iter_mut().zip(v.to_f32()) {
                *s += x;
            }
            e.1 += 1;
        }
    }
    let tmp = data.join(format!("{FILE}.tmp"));
    let mut w = BufWriter::new(std::fs::File::create(&tmp)?);
    w.write_all(MAGIC)?;
    w.write_all(&(DIM as u32).to_le_bytes())?;
    let mut hosts: Vec<_> = acc.into_iter().filter(|(_, (_, n))| *n >= min_pages).collect();
    hosts.sort_by(|a, b| a.0.cmp(&b.0));
    for (host, (sum, n)) in &hosts {
        let centered: Vec<f32> = sum.iter().zip(&global).map(|(s, g)| s / *n as f32 - g).collect();
        let norm = centered.iter().map(|x| x * x).sum::<f32>().sqrt().max(1e-9);
        let unit: Vec<f32> = centered.iter().map(|x| x / norm).collect();
        let v = Vector::from_f32(0, &unit);
        let hb = host.as_bytes();
        w.write_all(&(hb.len() as u16).to_le_bytes())?;
        w.write_all(hb)?;
        v.write_quantized(&mut w)?;
    }
    w.flush()?;
    drop(w);
    std::fs::rename(tmp, data.join(FILE))?;
    Ok(hosts.len())
}

impl SiteVectors {
    pub fn load(data: &Path) -> Option<Self> {
        let f = std::fs::File::open(data.join(FILE)).ok()?;
        let mut r = BufReader::new(f);
        let mut head = [0u8; 8];
        r.read_exact(&mut head).ok()?;
        if &head[..4] != MAGIC || u32::from_le_bytes(head[4..8].try_into().ok()?) as usize != DIM {
            return None;
        }
        let (mut hosts, mut vecs) = (Vec::new(), Vec::new());
        let mut len = [0u8; 2];
        while r.read_exact(&mut len).is_ok() {
            let mut hb = vec![0u8; u16::from_le_bytes(len) as usize];
            r.read_exact(&mut hb).ok()?;
            hosts.push(String::from_utf8(hb).ok()?);
            vecs.push(Vector::read_quantized(&mut r).ok()?);
        }
        let index = hosts.iter().enumerate().map(|(i, h)| (h.clone(), i)).collect();
        Some(SiteVectors { hosts, vecs, index })
    }

    pub fn len(&self) -> usize {
        self.hosts.len()
    }

    /// The sites most similar to `host` (similarity from 0 to 1), excluding the same domain.
    pub fn similar(&self, host: &str, n: usize) -> Vec<(String, f32)> {
        let Some(&i) = self.index.get(host) else { return vec![] };
        let q = self.vecs[i].to_f32();
        let me = root(host);
        let mut out: Vec<(String, f32)> = self
            .hosts
            .iter()
            .zip(&self.vecs)
            .filter(|(h, _)| root(h) != me)
            .map(|(h, v)| (h.clone(), v.cosine(&q)))
            .collect();
        out.sort_by(|a, b| b.1.total_cmp(&a.1));
        out.truncate(n);
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn domains() {
        assert_eq!(root("www.blog.esempio.it"), "esempio.it");
        assert_eq!(root("news.bbc.co.uk"), "bbc.co.uk");
        assert_eq!(root("esempio.it"), "esempio.it");
    }
}
