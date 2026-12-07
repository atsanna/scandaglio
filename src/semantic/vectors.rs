// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Archivio dei vettori delle pagine (data/vectors.bin): per ogni pagina id,
//! impronta del testo (per riusare il vettore se la pagina non cambia) e il
//! vettore ridotto a 384 byte (un byte per componente, con la sua scala).

use super::embed::DIM;
use anyhow::{Context, Result};
use std::collections::HashMap;
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

pub const FILE: &str = "vectors.bin";
const MAGIC: &[u8; 4] = b"SCV1";

#[derive(Clone)]
pub struct Vector {
    pub simhash: u64,
    scale: f32,
    /// Lunghezza del vettore ridotto (scala compresa), calcolata una volta sola.
    norm: f32,
    q: Vec<i8>,
}

impl Vector {
    pub fn from_f32(simhash: u64, v: &[f32]) -> Self {
        let max = v.iter().fold(0f32, |m, x| m.max(x.abs())).max(1e-9);
        let scale = max / 127.0;
        Self::new(simhash, scale, v.iter().map(|x| (x / scale).round().clamp(-127.0, 127.0) as i8).collect())
    }

    fn new(simhash: u64, scale: f32, q: Vec<i8>) -> Self {
        let norm = (q.iter().map(|a| (*a as f32).powi(2)).sum::<f32>()).sqrt() * scale;
        Vector { simhash, scale, norm, q }
    }

    /// Il vettore in numeri reali (scala compresa).
    pub fn to_f32(&self) -> Vec<f32> {
        self.q.iter().map(|x| *x as f32 * self.scale).collect()
    }

    /// Scala e componenti, come in vectors.bin (senza id e impronta).
    pub fn write_quantized(&self, w: &mut impl Write) -> Result<()> {
        w.write_all(&self.scale.to_le_bytes())?;
        w.write_all(&self.q.iter().map(|x| *x as u8).collect::<Vec<u8>>())?;
        Ok(())
    }

    pub fn read_quantized(r: &mut impl Read) -> Result<Self> {
        let mut buf = vec![0u8; 4 + DIM];
        r.read_exact(&mut buf)?;
        let scale = f32::from_le_bytes(buf[0..4].try_into()?);
        Ok(Self::new(0, scale, buf[4..].iter().map(|b| *b as i8).collect()))
    }

    /// Prodotto scalare con un vettore di numeri reali (scala compresa).
    pub fn dot(&self, other: &[f32]) -> f32 {
        self.q.iter().zip(other).map(|(a, b)| *a as f32 * b).sum::<f32>() * self.scale
    }

    /// Somiglianza coseno con un vettore normalizzato.
    pub fn cosine(&self, other: &[f32]) -> f32 {
        let dot: f32 = self.q.iter().zip(other).map(|(a, b)| *a as f32 * b).sum::<f32>() * self.scale;
        if self.norm == 0.0 { 0.0 } else { dot / self.norm }
    }
}

pub fn load(data: &Path) -> Result<HashMap<u64, Vector>> {
    let mut out = HashMap::new();
    scan(data, |id, v| {
        out.insert(id, v);
    })?;
    Ok(out)
}

/// Legge vectors.bin un vettore alla volta, senza tenerli tutti in memoria;
/// restituisce quanti ne ha letti (0 se il file manca).
pub fn scan(data: &Path, mut f: impl FnMut(u64, Vector)) -> Result<usize> {
    let Ok(file) = std::fs::File::open(data.join(FILE)) else { return Ok(0) };
    let mut r = BufReader::new(file);
    let mut head = [0u8; 8];
    r.read_exact(&mut head).context("vectors.bin troppo corto")?;
    anyhow::ensure!(&head[..4] == MAGIC, "vectors.bin non riconosciuto");
    anyhow::ensure!(u32::from_le_bytes(head[4..8].try_into()?) as usize == DIM, "dimensione dei vettori diversa");
    let mut buf = vec![0u8; 8 + 8 + 4 + DIM];
    let mut n = 0;
    while r.read_exact(&mut buf).is_ok() {
        let id = u64::from_le_bytes(buf[0..8].try_into()?);
        let simhash = u64::from_le_bytes(buf[8..16].try_into()?);
        let scale = f32::from_le_bytes(buf[16..20].try_into()?);
        let q = buf[20..].iter().map(|b| *b as i8).collect();
        f(id, Vector::new(simhash, scale, q));
        n += 1;
    }
    Ok(n)
}

pub fn save(data: &Path, vectors: &HashMap<u64, Vector>) -> Result<()> {
    let tmp = data.join(format!("{FILE}.tmp"));
    let mut w = BufWriter::new(std::fs::File::create(&tmp)?);
    w.write_all(MAGIC)?;
    w.write_all(&(DIM as u32).to_le_bytes())?;
    let mut ids: Vec<&u64> = vectors.keys().collect();
    ids.sort();
    for id in ids {
        let v = &vectors[id];
        w.write_all(&id.to_le_bytes())?;
        w.write_all(&v.simhash.to_le_bytes())?;
        w.write_all(&v.scale.to_le_bytes())?;
        w.write_all(&v.q.iter().map(|x| *x as u8).collect::<Vec<u8>>())?;
    }
    w.flush()?;
    drop(w);
    std::fs::rename(tmp, data.join(FILE))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn riduzione_e_somiglianza() {
        let mut a = vec![0f32; DIM];
        a[0] = 0.8;
        a[1] = 0.6;
        let v = Vector::from_f32(7, &a);
        assert!((v.cosine(&a) - 1.0).abs() < 0.01);
        let mut b = vec![0f32; DIM];
        b[2] = 1.0;
        assert!(v.cosine(&b).abs() < 0.01);
        let dir = std::env::temp_dir().join(format!("scandaglio-vec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        save(&dir, &HashMap::from([(42u64, v)])).unwrap();
        let back = load(&dir).unwrap();
        assert_eq!(back[&42].simhash, 7);
        let _ = std::fs::remove_dir_all(dir);
    }
}
