// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Archivio dei punteggi di qualità (data/quality.bin), accanto a vectors.bin:
//! per ogni pagina id e punteggio in un byte (punteggio × 50, da 0 a 250).
//! In testa la mediana dei punteggi (la pagina «tipica», che nell'ordinamento
//! vale 1) e l'impronta della testa che li ha calcolati.

use anyhow::{Context, Result};
use std::io::{BufReader, BufWriter, Read, Write};
use std::path::Path;

pub const FILE: &str = "quality.bin";
const MAGIC: &[u8; 4] = b"SCQ1";
/// Un byte per punteggio: 0-250 = punteggio × 50; NONE = non calcolato.
const STEP: f32 = 50.0;
pub const NONE: u8 = 255;

/// Punteggio in un byte.
pub fn encode(score: f32) -> u8 {
    (score.clamp(0.0, 5.0) * STEP).round() as u8
}

/// Il punteggio di un byte (None se non calcolato).
pub fn decode(b: u8) -> Option<f32> {
    (b != NONE).then(|| b as f32 / STEP)
}

/// Punteggi di tutte le pagine, in ordine di id (ricerca binaria).
#[derive(Default)]
pub struct Scores {
    ids: Vec<u64>,
    vals: Vec<u8>,
    /// Mediana dei punteggi: il valore neutro dell'ordinamento.
    pub median: f32,
    /// Impronta della testa che li ha calcolati.
    pub head: u64,
}

impl Scores {
    /// Da coppie (id, punteggio) in qualsiasi ordine.
    pub fn from_pairs(mut pairs: Vec<(u64, u8)>, head: u64) -> Self {
        pairs.sort_unstable_by_key(|p| p.0);
        pairs.dedup_by_key(|p| p.0);
        let mut sorted: Vec<u8> = pairs.iter().map(|p| p.1).collect();
        let median = if sorted.is_empty() {
            0.0
        } else {
            let mid = sorted.len() / 2;
            *sorted.select_nth_unstable(mid).1 as f32 / STEP
        };
        Scores { ids: pairs.iter().map(|p| p.0).collect(), vals: pairs.iter().map(|p| p.1).collect(), median, head }
    }

    pub fn len(&self) -> usize {
        self.ids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }

    /// Il byte del punteggio di una pagina (NONE se non c'è).
    pub fn byte(&self, id: u64) -> u8 {
        self.ids.binary_search(&id).map_or(NONE, |i| self.vals[i])
    }

    pub fn get(&self, id: u64) -> Option<f32> {
        decode(self.byte(id))
    }

    /// Pagine per fascia di punteggio: [0, 1), [1, 2), … [4, 5].
    pub fn histogram(&self) -> [u64; 5] {
        let mut h = [0u64; 5];
        for v in &self.vals {
            h[((*v as f32 / STEP) as usize).min(4)] += 1;
        }
        h
    }

    pub fn save(&self, data: &Path) -> Result<()> {
        let tmp = data.join(format!("{FILE}.tmp"));
        let mut w = BufWriter::new(std::fs::File::create(&tmp)?);
        w.write_all(MAGIC)?;
        w.write_all(&(self.ids.len() as u64).to_le_bytes())?;
        w.write_all(&self.median.to_le_bytes())?;
        w.write_all(&self.head.to_le_bytes())?;
        for (id, v) in self.ids.iter().zip(&self.vals) {
            w.write_all(&id.to_le_bytes())?;
            w.write_all(&[*v])?;
        }
        w.flush()?;
        drop(w);
        std::fs::rename(tmp, data.join(FILE))?;
        Ok(())
    }

    /// Legge quality.bin; None se manca.
    pub fn load(data: &Path) -> Result<Option<Self>> {
        let Ok(f) = std::fs::File::open(data.join(FILE)) else { return Ok(None) };
        let mut r = BufReader::new(f);
        let mut head = [0u8; 4 + 8 + 4 + 8];
        r.read_exact(&mut head).context("quality.bin troppo corto")?;
        anyhow::ensure!(&head[..4] == MAGIC, "quality.bin non riconosciuto");
        let n = u64::from_le_bytes(head[4..12].try_into()?) as usize;
        let median = f32::from_le_bytes(head[12..16].try_into()?);
        let fingerprint = u64::from_le_bytes(head[16..24].try_into()?);
        let mut body = Vec::with_capacity(n * 9);
        r.read_to_end(&mut body)?;
        anyhow::ensure!(body.len() == n * 9, "quality.bin incompleto");
        let mut ids = Vec::with_capacity(n);
        let mut vals = Vec::with_capacity(n);
        for rec in body.chunks_exact(9) {
            ids.push(u64::from_le_bytes(rec[..8].try_into()?));
            vals.push(rec[8]);
        }
        Ok(Some(Scores { ids, vals, median, head: fingerprint }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn salvataggio_e_lettura() {
        assert_eq!(encode(7.0), 250);
        assert_eq!(encode(-1.0), 0);
        assert_eq!(decode(encode(2.5)), Some(2.5));
        assert_eq!(decode(NONE), None);
        let s = Scores::from_pairs(vec![(9, encode(4.0)), (3, encode(1.0)), (5, encode(2.0)), (3, encode(1.0))], 77);
        assert_eq!(s.len(), 3);
        assert_eq!(s.median, 2.0);
        assert_eq!(s.get(9), Some(4.0));
        assert_eq!(s.get(4), None);
        assert_eq!(s.histogram(), [0, 1, 1, 0, 1]);
        let dir = std::env::temp_dir().join(format!("scandaglio-quality-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        s.save(&dir).unwrap();
        let back = Scores::load(&dir).unwrap().unwrap();
        assert_eq!((back.len(), back.median, back.head, back.get(5)), (3, 2.0, 77, Some(2.0)));
        assert!(Scores::load(&dir.join("manca")).unwrap().is_none());
        let _ = std::fs::remove_dir_all(dir);
    }
}
