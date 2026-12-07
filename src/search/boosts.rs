// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Pesi dei siti decisi dall'amministrazione: moltiplicano il punteggio delle
//! pagine di quel sito (e dei suoi sottodomini). Peso 0 = sito escluso.

use crate::settings::Settings;
use anyhow::Result;
use std::collections::HashMap;
use std::path::Path;

#[derive(Default, Debug)]
pub struct Boosts {
    pub version: i64,
    weights: HashMap<String, f32>,
}

impl Boosts {
    pub fn load(data: &Path) -> Result<Self> {
        let Some(s) = Settings::open_existing(data)? else { return Ok(Boosts::default()) };
        let weights = s.boosts()?.into_iter().map(|b| (b.site, b.weight as f32)).collect();
        Ok(Boosts { version: s.version()?, weights })
    }

    /// Pesi dati direttamente (per esempio quelli di un profilo di ordinamento).
    pub fn from_weights(pairs: impl IntoIterator<Item = (String, f32)>) -> Self {
        Boosts { version: 0, weights: pairs.into_iter().collect() }
    }

    #[cfg(test)]
    pub fn from_pairs(pairs: &[(&str, f32)]) -> Self {
        Boosts { version: 1, weights: pairs.iter().map(|(s, w)| (s.to_string(), *w)).collect() }
    }

    pub fn is_empty(&self) -> bool {
        self.weights.is_empty()
    }

    /// Peso del sito: vale la regola più specifica (it.wikipedia.org prima di wikipedia.org).
    pub fn weight_for(&self, host: &str) -> f32 {
        if self.weights.is_empty() {
            return 1.0;
        }
        // Dal sito intero ai domini superiori, senza allocare: si chiama per
        // centinaia di migliaia di siti quando si preparano i pesi di un segmento.
        let mut s = host.split(':').next().unwrap_or(host);
        loop {
            if let Some(w) = self.weights.get(s) {
                return *w;
            }
            match s.find('.') {
                Some(i) if s[i + 1..].contains('.') => s = &s[i + 1..],
                _ => return 1.0,
            }
        }
    }

    /// Siti esclusi dai risultati (peso 0).
    pub fn excluded(&self) -> impl Iterator<Item = &str> {
        self.weights.iter().filter(|(_, w)| **w <= 0.0).map(|(s, _)| s.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn piu_specifico_vince() {
        let b = Boosts::from_pairs(&[("wikipedia.org", 2.0), ("it.wikipedia.org", 4.0), ("spam.com", 0.0)]);
        assert_eq!(b.weight_for("it.wikipedia.org"), 4.0);
        assert_eq!(b.weight_for("de.wikipedia.org"), 2.0);
        assert_eq!(b.weight_for("www.esempio.it:8080"), 1.0);
        assert_eq!(b.excluded().collect::<Vec<_>>(), vec!["spam.com"]);
    }
}
