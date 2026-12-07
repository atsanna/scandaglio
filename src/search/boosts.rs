// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Site weights set by the admin: they multiply the score of the pages of that
//! site (and of its subdomains). Weight 0 = site excluded.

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

    /// Weights given directly (for example those of a ranking profile).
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

    /// Weight of the site: the most specific rule wins (it.wikipedia.org before wikipedia.org).
    pub fn weight_for(&self, host: &str) -> f32 {
        if self.weights.is_empty() {
            return 1.0;
        }
        // From the full host up to the parent domains, without allocating: this is
        // called for hundreds of thousands of sites when preparing a segment's weights.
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

    /// Sites excluded from the results (weight 0).
    pub fn excluded(&self) -> impl Iterator<Item = &str> {
        self.weights.iter().filter(|(_, w)| **w <= 0.0).map(|(s, _)| s.as_str())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn most_specific_wins() {
        let b = Boosts::from_pairs(&[("wikipedia.org", 2.0), ("it.wikipedia.org", 4.0), ("spam.com", 0.0)]);
        assert_eq!(b.weight_for("it.wikipedia.org"), 4.0);
        assert_eq!(b.weight_for("de.wikipedia.org"), 2.0);
        assert_eq!(b.weight_for("www.esempio.it:8080"), 1.0);
        assert_eq!(b.excluded().collect::<Vec<_>>(), vec!["spam.com"]);
    }
}
