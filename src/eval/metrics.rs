// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Misure di qualità di una lista di risultati rispetto ai risultati attesi.
//!
//! Ogni risultato atteso vale una volta sola: il primo risultato che lo
//! soddisfa prende il suo voto, i successivi che soddisfano solo risultati
//! attesi già usati valgono 0 (due pagine dello stesso sito atteso non contano
//! due volte). Se un risultato ne soddisfa più d'uno, prende il voto più alto
//! fra quelli non ancora usati.

use super::pattern::Expected;
use serde::{Deserialize, Serialize};

/// Risultati considerati per nDCG e richiamo, e per la precisione.
pub const DEPTH: usize = 10;
pub const PRECISION_AT: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scores {
    /// nDCG@10: guadagno scontato per posizione, diviso per quello ideale (0–1).
    pub ndcg: f64,
    /// Reciproco della posizione del primo risultato utile (0 se nessuno nei primi 10).
    pub mrr: f64,
    /// P@5: quota dei primi 5 risultati che sono utili.
    pub p5: f64,
    /// Recall@10: quota dei risultati attesi trovati nei primi 10.
    pub recall: f64,
}

impl Scores {
    /// Media di più misure (zero se l'elenco è vuoto).
    pub fn mean<'a>(all: impl IntoIterator<Item = &'a Scores>) -> Scores {
        let (mut sum, mut n) = (Scores::default(), 0.0);
        for s in all {
            sum.ndcg += s.ndcg;
            sum.mrr += s.mrr;
            sum.p5 += s.p5;
            sum.recall += s.recall;
            n += 1.0;
        }
        if n == 0.0 {
            return sum;
        }
        Scores { ndcg: sum.ndcg / n, mrr: sum.mrr / n, p5: sum.p5 / n, recall: sum.recall / n }
    }
}

/// Voto di ciascun risultato (0 = non atteso), nell'ordine dei risultati.
pub fn grades(urls: &[String], expected: &[Expected]) -> Vec<u8> {
    let mut used = vec![false; expected.len()];
    urls.iter()
        .map(|u| {
            let best = expected
                .iter()
                .enumerate()
                .filter(|(i, e)| !used[*i] && e.grade > 0 && e.matches(u))
                .max_by_key(|(i, e)| (e.grade, std::cmp::Reverse(*i)));
            match best {
                Some((i, e)) => {
                    used[i] = true;
                    e.grade
                }
                None => 0,
            }
        })
        .collect()
}

/// Guadagno scontato: (2^voto − 1) / log2(posizione + 1).
fn dcg(grades: impl Iterator<Item = u8>) -> f64 {
    grades.take(DEPTH).enumerate().map(|(i, g)| ((1u32 << g) - 1) as f64 / ((i + 2) as f64).log2()).sum()
}

/// Le misure di una lista: `got` sono i voti dei risultati (da `grades`),
/// `wanted` i voti dei risultati attesi. None se non c'è nessun risultato atteso.
pub fn score(got: &[u8], wanted: &[u8]) -> Option<Scores> {
    let wanted: Vec<u8> = wanted.iter().copied().filter(|g| *g > 0).collect();
    if wanted.is_empty() {
        return None;
    }
    let mut ideal = wanted.clone();
    ideal.sort_unstable_by(|a, b| b.cmp(a));
    let top = &got[..got.len().min(DEPTH)];
    let found = top.iter().filter(|g| **g > 0).count();
    let first = top.iter().position(|g| *g > 0);
    Some(Scores {
        ndcg: dcg(top.iter().copied()) / dcg(ideal.into_iter()),
        mrr: first.map_or(0.0, |p| 1.0 / (p + 1) as f64),
        p5: got.iter().take(PRECISION_AT).filter(|g| **g > 0).count() as f64 / PRECISION_AT as f64,
        recall: found as f64 / wanted.len() as f64,
    })
}

#[cfg(test)]
mod tests {
    use super::super::pattern::Kind;
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() < 1e-9
    }

    #[test]
    fn lista_perfetta_e_vuota() {
        let s = score(&[3, 2, 0, 0], &[3, 2]).unwrap();
        assert!(close(s.ndcg, 1.0) && close(s.mrr, 1.0) && close(s.recall, 1.0));
        assert!(close(s.p5, 0.4));
        let z = score(&[0; 10], &[3]).unwrap();
        assert_eq!(z, Scores::default());
        assert!(score(&[3], &[]).is_none());
        assert!(score(&[], &[0]).is_none());
    }

    #[test]
    fn posizioni_e_ordine() {
        // Unico atteso al terzo posto: nDCG = 1/log2(4) = 0,5; MRR = 1/3.
        let s = score(&[0, 0, 3], &[3]).unwrap();
        assert!(close(s.ndcg, 0.5), "{}", s.ndcg);
        assert!(close(s.mrr, 1.0 / 3.0));
        assert!(close(s.p5, 0.2));
        // Ordine invertito: (3 + 7/log2 3) / (7 + 3/log2 3).
        let s = score(&[2, 3], &[3, 2]).unwrap();
        let l3 = 3f64.log2();
        assert!(close(s.ndcg, (3.0 + 7.0 / l3) / (7.0 + 3.0 / l3)));
        // Oltre il decimo non conta.
        let mut got = vec![0u8; 11];
        got[10] = 3;
        let s = score(&got, &[3, 1]).unwrap();
        assert_eq!(s, Scores::default());
        // Metà degli attesi trovati.
        assert!(close(score(&[1, 0], &[1, 3]).unwrap().recall, 0.5));
    }

    #[test]
    fn ogni_atteso_vale_una_volta() {
        let exp = vec![
            Expected { kind: Kind::Host, value: "python.org".into(), grade: 2 },
            Expected { kind: Kind::Url, value: "https://www.python.org/".into(), grade: 3 },
        ];
        let urls: Vec<String> = ["https://docs.python.org/3/", "https://python.org", "https://www.python.org/about/", "https://altro.it/"]
            .map(String::from)
            .to_vec();
        // La documentazione prende il voto del sito; la home il suo; la terza pagina del sito niente.
        assert_eq!(grades(&urls, &exp), vec![2, 3, 0, 0]);
        // Un risultato che soddisfa entrambi prende il voto più alto.
        assert_eq!(grades(&urls[1..2], &exp), vec![3]);
    }

    #[test]
    fn medie() {
        let a = Scores { ndcg: 1.0, mrr: 1.0, p5: 0.2, recall: 1.0 };
        let b = Scores::default();
        let m = Scores::mean([&a, &b]);
        assert!(close(m.ndcg, 0.5) && close(m.p5, 0.1));
        assert_eq!(Scores::mean([]), Scores::default());
    }
}
