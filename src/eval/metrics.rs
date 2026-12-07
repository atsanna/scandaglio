// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Quality measures of a result list against the expected results.
//!
//! Each expected result counts only once: the first result that satisfies it
//! takes its grade, later results that only satisfy already-used expected
//! results are worth 0 (two pages of the same expected site do not count
//! twice). If a result satisfies more than one, it takes the highest grade
//! among those not yet used.

use super::pattern::Expected;
use serde::{Deserialize, Serialize};

/// Results considered for nDCG and recall, and for precision.
pub const DEPTH: usize = 10;
pub const PRECISION_AT: usize = 5;

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scores {
    /// nDCG@10: gain discounted by position, divided by the ideal one (0–1).
    pub ndcg: f64,
    /// Reciprocal of the position of the first useful result (0 if none in the top 10).
    pub mrr: f64,
    /// P@5: share of the top 5 results that are useful.
    pub p5: f64,
    /// Recall@10: share of the expected results found in the top 10.
    pub recall: f64,
}

impl Scores {
    /// Mean of several measures (zero if the list is empty).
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

/// Grade of each result (0 = not expected), in result order.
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

/// Discounted gain: (2^grade − 1) / log2(position + 1).
fn dcg(grades: impl Iterator<Item = u8>) -> f64 {
    grades.take(DEPTH).enumerate().map(|(i, g)| ((1u32 << g) - 1) as f64 / ((i + 2) as f64).log2()).sum()
}

/// The measures of a list: `got` are the grades of the results (from `grades`),
/// `wanted` the grades of the expected results. None if there is no expected result.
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
    fn perfect_and_empty_list() {
        let s = score(&[3, 2, 0, 0], &[3, 2]).unwrap();
        assert!(close(s.ndcg, 1.0) && close(s.mrr, 1.0) && close(s.recall, 1.0));
        assert!(close(s.p5, 0.4));
        let z = score(&[0; 10], &[3]).unwrap();
        assert_eq!(z, Scores::default());
        assert!(score(&[3], &[]).is_none());
        assert!(score(&[], &[0]).is_none());
    }

    #[test]
    fn positions_and_order() {
        // Single expected result in third place: nDCG = 1/log2(4) = 0.5; MRR = 1/3.
        let s = score(&[0, 0, 3], &[3]).unwrap();
        assert!(close(s.ndcg, 0.5), "{}", s.ndcg);
        assert!(close(s.mrr, 1.0 / 3.0));
        assert!(close(s.p5, 0.2));
        // Reversed order: (3 + 7/log2 3) / (7 + 3/log2 3).
        let s = score(&[2, 3], &[3, 2]).unwrap();
        let l3 = 3f64.log2();
        assert!(close(s.ndcg, (3.0 + 7.0 / l3) / (7.0 + 3.0 / l3)));
        // Beyond the tenth it does not count.
        let mut got = vec![0u8; 11];
        got[10] = 3;
        let s = score(&got, &[3, 1]).unwrap();
        assert_eq!(s, Scores::default());
        // Half of the expected results found.
        assert!(close(score(&[1, 0], &[1, 3]).unwrap().recall, 0.5));
    }

    #[test]
    fn each_expected_counts_once() {
        let exp = vec![
            Expected { kind: Kind::Host, value: "python.org".into(), grade: 2 },
            Expected { kind: Kind::Url, value: "https://www.python.org/".into(), grade: 3 },
        ];
        let urls: Vec<String> = ["https://docs.python.org/3/", "https://python.org", "https://www.python.org/about/", "https://altro.it/"]
            .map(String::from)
            .to_vec();
        // The docs page takes the site's grade; the home page its own; the third page of the site nothing.
        assert_eq!(grades(&urls, &exp), vec![2, 3, 0, 0]);
        // A result that satisfies both takes the higher grade.
        assert_eq!(grades(&urls[1..2], &exp), vec![3]);
    }

    #[test]
    fn means() {
        let a = Scores { ndcg: 1.0, mrr: 1.0, p5: 0.2, recall: 1.0 };
        let b = Scores::default();
        let m = Scores::mean([&a, &b]);
        assert!(close(m.ndcg, 0.5) && close(m.p5, 0.1));
        assert_eq!(Scores::mean([]), Scores::default());
    }
}
