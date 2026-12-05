//! Quasi-duplicati: simhash a 4 bande da 16 bit, distanza di Hamming ≤ 3.
//! Fra due copie resta quella con PageRank più alto.

use super::docs::Doc;
use std::collections::HashMap;

pub(crate) fn near_duplicates(docs: &[Doc], pr: &[f64]) -> Vec<bool> {
    let mut dup = vec![false; docs.len()];
    let mut buckets: HashMap<(u8, u16), Vec<usize>> = HashMap::new();
    for (i, d) in docs.iter().enumerate() {
        if d.body.len() < 300 {
            continue;
        }
        for b in 0..4u8 {
            buckets.entry((b, (d.simhash >> (b * 16)) as u16)).or_default().push(i);
        }
    }
    // Ordine fisso dei gruppi: lo stesso archivio dà sempre lo stesso indice.
    let mut groups: Vec<(&(u8, u16), &Vec<usize>)> = buckets.iter().collect();
    groups.sort_unstable_by_key(|(k, _)| **k);
    for (_, group) in groups {
        let group = &group[..group.len().min(300)];
        for (k, &a) in group.iter().enumerate() {
            for &b in &group[k + 1..] {
                if dup[a] || dup[b] {
                    continue;
                }
                if (docs[a].simhash ^ docs[b].simhash).count_ones() <= 3 {
                    dup[if pr[a] >= pr[b] { b } else { a }] = true;
                }
            }
        }
    }
    dup
}
