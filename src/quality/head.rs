// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! The classifier "head": a linear regression on the page's semantic vector
//! (384 numbers from multilingual-e5-small), giving a score from 0 to 5. The
//! one built into the executable (testa.json) was computed with
//! `scandaglio quality --train` on the human ratings of FineWeb-C (see
//! tools/esempi_qualita.py); quality.head points to a different one.

use crate::semantic::embed::DIM;
use crate::semantic::vectors::Vector;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::Path;

const BUILTIN: &str = include_str!("testa.json");

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Head {
    /// Where it comes from: data, licence, metrics (only for people reading the file).
    pub about: String,
    pub bias: f32,
    pub weights: Vec<f32>,
}

impl Head {
    /// The head built into the executable.
    pub fn builtin() -> Self {
        serde_json::from_str(BUILTIN).expect("testa.json is not valid")
    }

    /// The one in `quality.head` (path relative to the data folder), or the built-in one if empty.
    pub fn configured(data: &Path) -> Result<Self> {
        let path = crate::config::current().quality.head.trim().to_string();
        if path.is_empty() {
            return Ok(Self::builtin());
        }
        let p = data.join(&path);
        let h: Head = serde_json::from_str(&std::fs::read_to_string(&p).with_context(|| format!("reading {}", p.display()))?)
            .with_context(|| format!("{} is not a valid head", p.display()))?;
        h.check()?;
        Ok(h)
    }

    fn check(&self) -> Result<()> {
        anyhow::ensure!(self.weights.len() == DIM, "the head has {} weights instead of {DIM}", self.weights.len());
        anyhow::ensure!(self.bias.is_finite() && self.weights.iter().all(|w| w.is_finite()), "the head contains invalid values");
        Ok(())
    }

    /// Score of a stored vector (from 0 to 5).
    pub fn score(&self, v: &Vector) -> f32 {
        (v.dot(&self.weights) + self.bias).clamp(0.0, 5.0)
    }

    /// Score of a float vector, unclamped (to measure training).
    pub fn raw(&self, v: &[f32]) -> f32 {
        v.iter().zip(&self.weights).map(|(a, b)| a * b).sum::<f32>() + self.bias
    }

    /// Fingerprint of the weights: changes when the head changes.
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
    fn builtin_head() {
        let h = Head::builtin();
        h.check().unwrap();
        assert!(!h.about.is_empty());
        // A zero vector scores just the bias; scores stay between 0 and 5.
        let zero = Vector::from_f32(0, &[0.0; DIM]);
        assert!((h.score(&zero) - h.bias.clamp(0.0, 5.0)).abs() < 1e-6);
        let mut big = vec![0f32; DIM];
        big[0] = 1.0;
        let s = Head { about: String::new(), bias: 10.0, weights: vec![1.0; DIM] };
        assert_eq!(s.score(&Vector::from_f32(0, &big)), 5.0);
        assert_ne!(s.fingerprint(), h.fingerprint());
    }
}
