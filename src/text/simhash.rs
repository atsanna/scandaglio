// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Text fingerprints: FNV-1a, and simhash for near-duplicates.

use unicode_segmentation::UnicodeSegmentation;

pub fn fnv64(s: &str) -> u64 {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// 64-bit simhash over triples of consecutive words: nearly identical texts
/// give fingerprints that differ by only a few bits.
pub fn simhash(text: &str) -> u64 {
    let words: Vec<String> = text.unicode_words().take(8000).map(|w| w.to_lowercase()).collect();
    let mut v = [0i32; 64];
    let mut add = |h: u64| {
        for (i, slot) in v.iter_mut().enumerate() {
            if (h >> i) & 1 == 1 {
                *slot += 1;
            } else {
                *slot -= 1;
            }
        }
    };
    if words.len() >= 3 {
        for w in words.windows(3) {
            add(fnv64(&w.join(" ")));
        }
    } else {
        for w in &words {
            add(fnv64(w));
        }
    }
    let mut out = 0u64;
    for (i, slot) in v.iter().enumerate() {
        if *slot > 0 {
            out |= 1 << i;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simhash_near_texts() {
        let a = "il gatto dorme sul divano rosso del salotto tutto il giorno";
        let b = "il gatto dorme sul divano rosso del salotto tutto il pomeriggio";
        assert!((simhash(a) ^ simhash(b)).count_ones() < 20);
    }
}
