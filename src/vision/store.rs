// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Store of image vectors (data/image_vectors.bin): one vector per distinct
//! image (key: hash of the address), in half precision (f16, 2 bytes per
//! component); the images that could not be read, with the date of the attempt
//! (retried after images.retry_days); and where each image sits in the index
//! (page and position), to show it in the results.
//!
//! Format, all little-endian: "SCI1", dimension (u32), model name
//! (u16 + bytes); vectors (u64 count, then hash u64 + dimension × f16);
//! failed (u64 count, then hash u64 + date i64); positions (u64 count,
//! then hash u64 + page u64 + position u16, KEY_OG for the preview image).

use anyhow::{Context, Result};
use half::f16;
use half::slice::HalfFloatSliceExt;
use rayon::prelude::*;
use std::collections::HashMap;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

pub const FILE: &str = "image_vectors.bin";
const MAGIC: &[u8; 4] = b"SCI1";
/// Position of the page's preview image (og:image).
pub const KEY_OG: u16 = u16::MAX;

/// Where an image appears: page and position among its images.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Ref {
    pub hash: u64,
    pub doc: u64,
    pub key: u16,
}

/// Hash of an image's address.
pub fn url_hash(url: &str) -> u64 {
    crate::text::fnv64(url.trim())
}

#[derive(Default)]
pub struct Store {
    pub model: String,
    pub dim: usize,
    keys: Vec<u64>,
    rows: Vec<f16>,
    /// Hash → row, to reuse vectors (built only when needed).
    pos: HashMap<u64, u32>,
    pub failed: HashMap<u64, i64>,
    /// Sorted by hash.
    refs: Vec<Ref>,
}

impl Store {
    pub fn new(model: &str, dim: usize) -> Self {
        Store { model: model.to_string(), dim, ..Default::default() }
    }

    /// Images with a vector.
    pub fn len(&self) -> usize {
        self.keys.len()
    }

    pub fn is_empty(&self) -> bool {
        self.keys.is_empty()
    }

    /// Images with a vector and unreadable images, reading only the file's
    /// counts (for the admin pages); None if the file is missing.
    pub fn counts(data: &Path) -> Option<(usize, usize)> {
        use std::io::{Seek, SeekFrom};
        let mut r = BufReader::new(std::fs::File::open(data.join(FILE)).ok()?);
        let mut magic = [0u8; 4];
        r.read_exact(&mut magic).ok()?;
        if &magic != MAGIC {
            return None;
        }
        let dim = read_u32(&mut r).ok()? as i64;
        let name = read_u16(&mut r).ok()? as i64;
        r.seek(SeekFrom::Current(name)).ok()?;
        let n = read_u64(&mut r).ok()?;
        r.seek(SeekFrom::Current(n as i64 * (8 + 2 * dim))).ok()?;
        let failed = read_u64(&mut r).ok()?;
        Some((n as usize, failed as usize))
    }

    fn index(&mut self) {
        if self.pos.len() != self.keys.len() {
            self.pos = self.keys.iter().enumerate().map(|(i, k)| (*k, i as u32)).collect();
        }
    }

    pub fn contains(&mut self, hash: u64) -> bool {
        self.index();
        self.pos.contains_key(&hash)
    }

    /// An image's vector, in half precision.
    pub fn get(&mut self, hash: u64) -> Option<&[f16]> {
        self.index();
        let i = *self.pos.get(&hash)? as usize;
        Some(&self.rows[i * self.dim..(i + 1) * self.dim])
    }

    /// Adds (or replaces) an image's vector.
    pub fn push(&mut self, hash: u64, v: &[f32]) {
        let mut h = vec![f16::ZERO; self.dim];
        h.convert_from_f32_slice(&v[..self.dim.min(v.len())]);
        self.push_f16(hash, &h);
    }

    pub fn push_f16(&mut self, hash: u64, v: &[f16]) {
        debug_assert_eq!(v.len(), self.dim);
        self.index();
        if let Some(&i) = self.pos.get(&hash) {
            let i = i as usize;
            self.rows[i * self.dim..(i + 1) * self.dim].copy_from_slice(v);
            return;
        }
        self.pos.insert(hash, self.keys.len() as u32);
        self.keys.push(hash);
        self.rows.extend_from_slice(v);
        self.failed.remove(&hash);
    }

    /// Replaces the positions of the images in the index.
    pub fn set_refs(&mut self, mut refs: Vec<Ref>) {
        refs.sort_unstable();
        refs.dedup();
        self.refs = refs;
    }

    /// The positions of an image (pages that use it).
    pub fn refs_of(&self, hash: u64) -> &[Ref] {
        let start = self.refs.partition_point(|r| r.hash < hash);
        let end = start + self.refs[start..].partition_point(|r| r.hash == hash);
        &self.refs[start..end]
    }

    /// The `k` images nearest to the normalised vector `q`, with similarity at
    /// least `min`: (similarity, hash), nearest first. Compares against all of
    /// them (in parallel): a few milliseconds even with hundreds of thousands.
    pub fn nearest(&self, q: &[f32], k: usize, min: f32) -> Vec<(f32, u64)> {
        if self.dim == 0 || q.len() != self.dim || k == 0 {
            return vec![];
        }
        const CHUNK: usize = 2048;
        let dim = self.dim;
        let mut best: Vec<(f32, u32)> = self
            .rows
            .par_chunks(CHUNK * dim)
            .enumerate()
            .flat_map_iter(|(c, block)| {
                let mut buf = vec![0f32; dim];
                let mut out = Vec::new();
                for (j, row) in block.chunks_exact(dim).enumerate() {
                    row.convert_to_f32_slice(&mut buf);
                    let s = dot(&buf, q);
                    if s >= min {
                        out.push((s, (c * CHUNK + j) as u32));
                    }
                }
                out
            })
            .collect();
        if best.len() > k {
            best.select_nth_unstable_by(k - 1, |a, b| b.0.total_cmp(&a.0));
            best.truncate(k);
        }
        best.sort_unstable_by(|a, b| b.0.total_cmp(&a.0));
        best.into_iter().map(|(s, i)| (s, self.keys[i as usize])).collect()
    }

    /// Reads the store; None if missing.
    pub fn load(data: &Path) -> Result<Option<Store>> {
        let Ok(file) = std::fs::File::open(data.join(FILE)) else { return Ok(None) };
        let mut r = BufReader::with_capacity(1 << 20, file);
        let mut magic = [0u8; 4];
        r.read_exact(&mut magic).context("image_vectors.bin too short")?;
        anyhow::ensure!(&magic == MAGIC, "image_vectors.bin not recognised");
        let dim = read_u32(&mut r)? as usize;
        anyhow::ensure!(dim > 0 && dim <= 8192, "image_vectors.bin: invalid vector dimension");
        let mut name = vec![0u8; read_u16(&mut r)? as usize];
        r.read_exact(&mut name)?;
        let mut s = Store::new(&String::from_utf8_lossy(&name), dim);
        let n = read_u64(&mut r)? as usize;
        s.keys.reserve_exact(n);
        s.rows.reserve_exact(n * dim);
        let mut buf = vec![0u8; dim * 2];
        for _ in 0..n {
            s.keys.push(read_u64(&mut r)?);
            r.read_exact(&mut buf)?;
            s.rows.extend(buf.chunks_exact(2).map(|b| f16::from_bits(u16::from_le_bytes([b[0], b[1]]))));
        }
        for _ in 0..read_u64(&mut r)? {
            let h = read_u64(&mut r)?;
            s.failed.insert(h, read_u64(&mut r)? as i64);
        }
        let n = read_u64(&mut r)? as usize;
        s.refs.reserve_exact(n);
        for _ in 0..n {
            let hash = read_u64(&mut r)?;
            let doc = read_u64(&mut r)?;
            s.refs.push(Ref { hash, doc, key: read_u16(&mut r)? });
        }
        s.refs.sort_unstable();
        Ok(Some(s))
    }

    /// Writes the store (to a temporary file, then swaps it in: the server never reads a half-written file).
    pub fn save(&self, data: &Path) -> Result<()> {
        let tmp = data.join(format!("{FILE}.tmp"));
        let mut w = BufWriter::with_capacity(1 << 20, std::fs::File::create(&tmp)?);
        w.write_all(MAGIC)?;
        w.write_all(&(self.dim as u32).to_le_bytes())?;
        let name = self.model.as_bytes();
        w.write_all(&(name.len().min(u16::MAX as usize) as u16).to_le_bytes())?;
        w.write_all(&name[..name.len().min(u16::MAX as usize)])?;
        w.write_all(&(self.keys.len() as u64).to_le_bytes())?;
        for (i, k) in self.keys.iter().enumerate() {
            w.write_all(&k.to_le_bytes())?;
            for x in &self.rows[i * self.dim..(i + 1) * self.dim] {
                w.write_all(&x.to_bits().to_le_bytes())?;
            }
        }
        w.write_all(&(self.failed.len() as u64).to_le_bytes())?;
        for (h, t) in &self.failed {
            w.write_all(&h.to_le_bytes())?;
            w.write_all(&t.to_le_bytes())?;
        }
        w.write_all(&(self.refs.len() as u64).to_le_bytes())?;
        for r in &self.refs {
            w.write_all(&r.hash.to_le_bytes())?;
            w.write_all(&r.doc.to_le_bytes())?;
            w.write_all(&r.key.to_le_bytes())?;
        }
        w.flush()?;
        drop(w);
        std::fs::rename(tmp, data.join(FILE))?;
        Ok(())
    }
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    // Eight partial sums: the compiler keeps them in vector registers.
    let mut s = [0f32; 8];
    let (ca, cb) = (a.chunks_exact(8), b.chunks_exact(8));
    let (ra, rb) = (ca.remainder(), cb.remainder());
    for (x, y) in ca.zip(cb) {
        for i in 0..8 {
            s[i] += x[i] * y[i];
        }
    }
    let tail: f32 = ra.iter().zip(rb).map(|(x, y)| x * y).sum();
    s.iter().sum::<f32>() + tail
}

fn read_u16(r: &mut impl Read) -> Result<u16> {
    let mut b = [0u8; 2];
    r.read_exact(&mut b)?;
    Ok(u16::from_le_bytes(b))
}

fn read_u32(r: &mut impl Read) -> Result<u32> {
    let mut b = [0u8; 4];
    r.read_exact(&mut b)?;
    Ok(u32::from_le_bytes(b))
}

fn read_u64(r: &mut impl Read) -> Result<u64> {
    let mut b = [0u8; 8];
    r.read_exact(&mut b)?;
    Ok(u64::from_le_bytes(b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(dim: usize, i: usize) -> Vec<f32> {
        let mut v = vec![0f32; dim];
        v[i % dim] = 1.0;
        v
    }

    #[test]
    fn save_and_reuse() {
        let dir = std::env::temp_dir().join(format!("scandaglio-imgvec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(Store::load(&dir).unwrap().is_none());
        let mut s = Store::new("google/siglip2-base-patch16-256", 16);
        s.push(url_hash("https://a.it/1.jpg"), &unit(16, 1));
        s.push(url_hash("https://a.it/2.jpg"), &unit(16, 2));
        // The same address a second time replaces the vector, it does not duplicate it.
        s.push(url_hash("https://a.it/2.jpg"), &unit(16, 3));
        s.failed.insert(url_hash("https://b.it/rotta.png"), 1_700_000_000);
        s.set_refs(vec![
            Ref { hash: url_hash("https://a.it/2.jpg"), doc: 9, key: 0 },
            Ref { hash: url_hash("https://a.it/1.jpg"), doc: 7, key: KEY_OG },
            Ref { hash: url_hash("https://a.it/2.jpg"), doc: 8, key: 3 },
            Ref { hash: url_hash("https://a.it/2.jpg"), doc: 8, key: 3 },
        ]);
        s.save(&dir).unwrap();
        let mut back = Store::load(&dir).unwrap().unwrap();
        assert_eq!((back.len(), back.dim, back.model.as_str()), (2, 16, "google/siglip2-base-patch16-256"));
        assert_eq!(back.failed.get(&url_hash("https://b.it/rotta.png")), Some(&1_700_000_000));
        assert_eq!(Store::counts(&dir), Some((2, 1)));
        assert_eq!(back.refs_of(url_hash("https://a.it/2.jpg")).iter().map(|r| (r.doc, r.key)).collect::<Vec<_>>(), vec![(8, 3), (9, 0)]);
        assert_eq!(back.refs_of(url_hash("https://a.it/1.jpg"))[0].key, KEY_OG);
        assert!(back.refs_of(12345).is_empty());
        // Reuse: the vector read is copied as is into a new store.
        let old = back.get(url_hash("https://a.it/2.jpg")).unwrap().to_vec();
        assert_eq!(old[3].to_f32(), 1.0);
        let mut fresh = Store::new(&back.model, back.dim);
        fresh.push_f16(url_hash("https://a.it/2.jpg"), &old);
        assert!(fresh.contains(url_hash("https://a.it/2.jpg")) && !fresh.contains(url_hash("https://a.it/1.jpg")));
        let near = back.nearest(&unit(16, 3), 5, 0.5);
        assert_eq!(near, vec![(1.0, url_hash("https://a.it/2.jpg"))]);
        assert!(back.nearest(&unit(16, 5), 5, 0.5).is_empty());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn nearest_in_order() {
        let dim = 64;
        let mut s = Store::new("m", dim);
        // 5000 vectors: several blocks of the parallel comparison.
        for i in 0..5000u64 {
            let mut v = vec![0f32; dim];
            // Three clearly distinct vectors at the top (half precision has about three digits).
            v[0] = match i {
                4999 => 1.0,
                4998 => 0.95,
                4997 => 0.9,
                _ => 0.5 * i as f32 / 5000.0,
            };
            v[1] = (1.0 - v[0] * v[0]).sqrt();
            s.push(i, &v);
        }
        let mut q = vec![0f32; dim];
        q[0] = 1.0;
        let near = s.nearest(&q, 3, 0.0);
        assert_eq!(near.iter().map(|x| x.1).collect::<Vec<_>>(), vec![4999, 4998, 4997]);
        assert_eq!(s.nearest(&q, 10_000, 0.92).len(), 2);
        assert_eq!(s.nearest(&q, 10_000, 0.0).len(), 5000);
    }

    /// Time of the nearest-neighbour search over 200 000 images of 768 components (with --nocapture).
    #[test]
    #[ignore]
    fn nearest_speed() {
        let dim = 768;
        let mut s = Store::new("m", dim);
        let mut x = 1u64;
        for i in 0..200_000u64 {
            let v: Vec<f32> = (0..dim)
                .map(|_| {
                    x = x.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                    ((x >> 40) as f32 / (1u64 << 24) as f32) - 0.5
                })
                .collect();
            s.push(i, &v);
        }
        let q = vec![0.036f32; dim];
        let _ = s.nearest(&q, 200, 0.0);
        let t = std::time::Instant::now();
        for _ in 0..10 {
            let _ = s.nearest(&q, 200, 0.0);
        }
        eprintln!("200 000 images: {:?} per query", t.elapsed() / 10);
    }
}
