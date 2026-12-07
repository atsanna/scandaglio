// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Immagini cercate per contenuto ([images], spente di default): un modello
//! immagini–testo multilingue (SigLIP 2, in locale con candle) trasforma le
//! immagini delle pagine indicizzate e le ricerche in vettori dello stesso
//! spazio, così «tramonto sul mare» trova le foto di tramonti anche senza
//! testo alternativo. I vettori si calcolano a parte (scandaglio immagini), a
//! bassa priorità; nella scheda Immagini i risultati trovati per contenuto si
//! fondono con quelli trovati per testo.

pub mod download;
pub mod job;
pub mod model;
pub mod store;

use std::collections::HashMap;
use std::hash::Hash;

/// Fusione di più ordinamenti per posizione (reciprocal rank fusion): ogni
/// elenco dà a ciascun elemento peso / (k + posizione); vince la somma più alta.
/// A pari punteggio resta l'ordine del primo elenco in cui l'elemento compare.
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
    fn fusione_per_posizione() {
        let text = ["a", "b", "c"];
        let visual = ["c", "d", "a"];
        // Alla pari: «a» e «c» compaiono in entrambi e salgono in cima.
        let f = fuse(&[(&text[..], 1.0), (&visual[..], 1.0)], 60.0);
        assert_eq!(&f[..2], &["a", "c"]);
        assert_eq!(f.len(), 4);
        // Peso 0 per il contenuto: resta l'ordine per testo, senza le immagini solo visive.
        assert_eq!(fuse(&[(&text[..], 1.0), (&visual[..], 0.0)], 60.0), vec!["a", "b", "c"]);
        // Senza risultati per testo: l'ordine per contenuto.
        assert_eq!(fuse(&[(&[][..], 1.0), (&visual[..], 1.0)], 60.0), vec!["c", "d", "a"]);
        // Il contenuto pesa di più: «d» (secondo per contenuto) supera «b» (secondo per testo).
        let f = fuse(&[(&text[..], 1.0), (&visual[..], 2.0)], 60.0);
        assert!(f.iter().position(|x| *x == "d") < f.iter().position(|x| *x == "b"));
    }
}
