// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Images searched by content ([images], off by default): a multilingual
//! image–text model (SigLIP 2, run locally with candle) turns the images of
//! indexed pages and the queries into vectors in the same space, so "sunset
//! over the sea" finds photos of sunsets even without alt text. The vectors
//! are computed separately (scandaglio images), at low priority; in the
//! Images tab the results found by content are merged with those found by text.

pub mod download;
pub mod job;
pub mod model;
pub mod store;

use std::collections::HashMap;
use std::hash::Hash;

/// Merges several rankings by position (reciprocal rank fusion): each list
/// gives every item weight / (k + position); the highest sum wins.
/// On equal scores, the order of the first list the item appears in is kept.
pub fn fuse<K: Hash + Eq + Clone>(lists: &[(&[K], f32)], k: f32) -> Vec<K> {
    let mut score: HashMap<K, (f32, usize)> = HashMap::new();
    let mut order = 0usize;
    for (list, weight) in lists {
        for (r, key) in list.iter().enumerate() {
            let e = score.entry(key.clone()).or_insert_with(|| {
                order += 1;
                (0.0, order)
            });
            e.0 += weight / (k + r as f32 + 1.0);
        }
    }
    let mut v: Vec<(K, (f32, usize))> = score.into_iter().filter(|(_, (s, _))| *s > 0.0).collect();
    v.sort_by(|a, b| b.1.0.total_cmp(&a.1.0).then(a.1.1.cmp(&b.1.1)));
    v.into_iter().map(|(key, _)| key).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fusion_by_position() {
        let text = ["a", "b", "c"];
        let visual = ["c", "d", "a"];
        // Equal weights: "a" and "c" appear in both and rise to the top.
        let f = fuse(&[(&text[..], 1.0), (&visual[..], 1.0)], 60.0);
        assert_eq!(&f[..2], &["a", "c"]);
        assert_eq!(f.len(), 4);
        // Weight 0 for content: the text order stays, without the visual-only images.
        assert_eq!(fuse(&[(&text[..], 1.0), (&visual[..], 0.0)], 60.0), vec!["a", "b", "c"]);
        // No text results: the content order.
        assert_eq!(fuse(&[(&[][..], 1.0), (&visual[..], 1.0)], 60.0), vec!["c", "d", "a"]);
        // Content weighs more: "d" (second by content) beats "b" (second by text).
        let f = fuse(&[(&text[..], 1.0), (&visual[..], 2.0)], 60.0);
        assert!(f.iter().position(|x| *x == "d") < f.iter().position(|x| *x == "b"));
    }
}
