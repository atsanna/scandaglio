// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! La «testa» del classificatore: una regressione lineare sul vettore
//! semantico della pagina (384 numeri di multilingual-e5-small), che dà un
//! punteggio da 0 a 5. Quella inclusa nell'eseguibile (testa.json) è stata
//! calcolata con `scandaglio qualita --addestra` sui giudizi umani di
//! FineWeb-C (vedi tools/esempi_qualita.py); quality.head ne indica un'altra.

use crate::semantic::embed::DIM;
use crate::semantic::vectors::Vector;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

const BUILTIN: &str = include_str!("testa.json");

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Head {
    /// Da dove viene: dati, licenza, misure (solo per chi legge il file).
    pub about: String,
    pub bias: f32,
    pub weights: Vec<f32>,
}

impl Head {
    /// La testa inclusa nell'eseguibile.
    pub fn builtin() -> Self {
        serde_json::from_str(BUILTIN).expect("testa.json non valida")
    }

    /// Quella di `quality.head` (percorso relativo alla cartella dei dati), o l'inclusa se vuoto.
    pub fn configured(data: &Path) -> Result<Self> {
        let path = crate::config::current().quality.head.trim().to_string();
        if path.is_empty() {
            return Ok(Self::builtin());
        }
        let p = data.join(&path);
        let h: Head = serde_json::from_str(&std::fs::read_to_string(&p).with_context(|| format!("lettura di {}", p.display()))?)
            .with_context(|| format!("{} non è una testa valida", p.display()))?;
        h.check()?;
        Ok(h)
    }

    fn check(&self) -> Result<()> {
        anyhow::ensure!(self.weights.len() == DIM, "la testa ha {} pesi invece di {DIM}", self.weights.len());
        anyhow::ensure!(self.bias.is_finite() && self.weights.iter().all(|w| w.is_finite()), "la testa contiene valori non validi");
        Ok(())
    }

    /// Punteggio di un vettore salvato (da 0 a 5).
    pub fn score(&self, v: &Vector) -> f32 {
        (v.dot(&self.weights) + self.bias).clamp(0.0, 5.0)
    }

    /// Punteggio di un vettore in numeri reali, senza limiti (per misurare l'addestramento).
    pub fn raw(&self, v: &[f32]) -> f32 {
        v.iter().zip(&self.weights).map(|(a, b)| a * b).sum::<f32>() + self.bias
    }

    /// Impronta dei pesi: cambia quando cambia la testa.
    pub fn fingerprint(&self) -> u64 {
        let mut h: u64 = 0xcbf29ce484222325;
        for x in std::iter::once(self.bias).chain(self.weights.iter().copied()) {
            for b in x.to_le_bytes() {
                h = (h ^ b as u64).wrapping_mul(0x100000001b3);
            }
        }
        h
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn testa_inclusa() {
        let h = Head::builtin();
        h.check().unwrap();
        assert!(!h.about.is_empty());
        // Un vettore nullo vale il solo termine noto; i punteggi restano fra 0 e 5.
        let zero = Vector::from_f32(0, &[0.0; DIM]);
        assert!((h.score(&zero) - h.bias.clamp(0.0, 5.0)).abs() < 1e-6);
        let mut big = vec![0f32; DIM];
        big[0] = 1.0;
        let s = Head { about: String::new(), bias: 10.0, weights: vec![1.0; DIM] };
        assert_eq!(s.score(&Vector::from_f32(0, &big)), 5.0);
        assert_ne!(s.fingerprint(), h.fingerprint());
    }
}
