// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Summary of a run for the command line: averages per configuration, nDCG of
//! each query with the differences, best and worst, expected results missing
//! from the index.

use super::metrics::Scores;
use super::runs::{QueryRun, Run};

fn cut(s: &str, n: usize) -> String {
    if s.chars().count() <= n { s.to_string() } else { format!("{}…", s.chars().take(n - 1).collect::<String>()) }
}

fn ndcg(q: &QueryRun) -> String {
    q.scores.map_or("  -  ".into(), |s| format!("{:.3}", s.ndcg))
}

pub fn print(run: &Run) {
    let Some(first) = run.variants.first() else { return };
    let with = first.judged;
    println!(
        "Evaluation: {} queries ({with} with expected results), {} pages in the index, {:.0} s",
        first.queries.len(),
        run.docs,
        run.seconds
    );
    println!("\n{:<28} {:>8} {:>6} {:>6} {:>6} {:>10} {:>8}", "configuration", "nDCG@10", "MRR", "P@5", "R@10", "reranked", "ms");
    for v in &run.variants {
        let a = v.avg;
        println!("{:<28} {:>8.3} {:>6.3} {:>6.3} {:>6.3} {:>10} {:>8.0}", cut(&v.name, 28), a.ndcg, a.mrr, a.p5, a.recall, v.reranked, v.ms);
        if !v.overrides.is_empty() {
            println!("  {}", v.overrides);
        }
        // Mean nDCG per query type: navigational and informational.
        let by_kind = |k: &str| Scores::mean(v.queries.iter().filter(|q| q.kind == k).filter_map(|q| q.scores.as_ref())).ndcg;
        println!("  nDCG@10 navigational {:.3} · informational {:.3}", by_kind("nav"), by_kind("info"));
    }
    // nDCG of each query: the first configuration and the differences of the others.
    print!("\n{:<40} {:>4} {:>7}", "query (nDCG@10)", "", cut(&first.name, 7));
    for v in &run.variants[1..] {
        print!(" {:>8}", cut(&v.name, 8));
    }
    println!();
    for (i, q) in first.queries.iter().enumerate() {
        print!("{:<40} {:>4} {:>7}", cut(&q.text, 40), q.lang, ndcg(q));
        for v in &run.variants[1..] {
            let other = &v.queries[i];
            match (q.scores, other.scores) {
                (Some(a), Some(b)) if (b.ndcg - a.ndcg).abs() >= 0.0005 => print!(" {:>+8.3}", b.ndcg - a.ndcg),
                (Some(_), Some(_)) => print!(" {:>8}", "="),
                _ => print!(" {:>8}", "-"),
            }
        }
        println!();
    }
    let mut judged: Vec<&QueryRun> = first.queries.iter().filter(|q| q.scores.is_some()).collect();
    judged.sort_by(|a, b| b.scores.unwrap().ndcg.total_cmp(&a.scores.unwrap().ndcg).then(a.text.cmp(&b.text)));
    let show = |title: &str, list: &[&QueryRun]| {
        println!("\n{title} ({}):", first.name);
        for q in list {
            let top = q.hits.first().map(|(u, g)| format!("{u} [{g}]")).unwrap_or_default();
            println!("  {:.3}  {} ({})  → {}", q.scores.unwrap().ndcg, q.text, q.lang, cut(&top, 80));
        }
    };
    let perfect = judged.iter().filter(|q| q.scores.unwrap().ndcg >= 0.9995).count();
    show(&format!("The 5 best, alphabetical on ties ({perfect} at 1.000)"), &judged[..judged.len().min(5)]);
    let worst: Vec<&QueryRun> = judged.iter().rev().take(5).copied().collect();
    show("The 5 worst", &worst);
    let none: Vec<&QueryRun> = first.queries.iter().filter(|q| q.scores.is_none()).collect();
    if !none.is_empty() {
        println!("\nNo expected answer in the index (first result):");
        for q in none {
            println!("  {} ({}) → {}", q.text, q.lang, q.hits.first().map_or("no results", |(u, _)| u.as_str()));
        }
    }
    if !run.missing.is_empty() {
        println!("\nExpected results that are not in the index:");
        for (q, e) in &run.missing {
            println!("  {q}: {e}");
        }
    }
}
