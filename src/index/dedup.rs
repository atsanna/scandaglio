// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Quasi-duplicati: simhash a 4 bande da 16 bit, distanza di Hamming ≤ 3.
//! Fra due copie resta quella con PageRank più alto.

use super::docs::Meta;
use std::collections::HashMap;

pub(crate) fn near_duplicates(metas: &[Meta], pr: &[f64]) -> Vec<bool> {
    let mut dup = vec![false; metas.len()];
    let mut buckets: HashMap<(u8, u16), Vec<u32>> = HashMap::new();
    for (i, m) in metas.iter().enumerate() {
        if !m.long {
            continue;
        }
        for b in 0..4u8 {
            buckets.entry((b, (m.simhash >> (b * 16)) as u16)).or_default().push(i as u32);
        }
    }
    // Ordine fisso dei gruppi: lo stesso archivio dà sempre lo stesso indice.
    let mut groups: Vec<(&(u8, u16), &Vec<u32>)> = buckets.iter().collect();
    groups.sort_unstable_by_key(|(k, _)| **k);
    for (_, group) in groups {
        let group = &group[..group.len().min(300)];
        for (k, &a) in group.iter().enumerate() {
            for &b in &group[k + 1..] {
                let (a, b) = (a as usize, b as usize);
                if dup[a] || dup[b] {
                    continue;
                }
                if (metas[a].simhash ^ metas[b].simhash).count_ones() <= 3 {
                    dup[if pr[a] >= pr[b] { b } else { a }] = true;
                }
            }
        }
    }
    dup
}
