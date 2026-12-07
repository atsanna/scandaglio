// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Riassunto di un'esecuzione per la riga di comando: medie per configurazione,
//! nDCG di ogni ricerca con le differenze, migliori e peggiori, risultati
//! attesi assenti dall'indice.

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
        "Valutazione: {} ricerche ({with} con risultati attesi), {} pagine nell'indice, {:.0} s",
        first.queries.len(),
        run.docs,
        run.seconds
    );
    println!("\n{:<28} {:>8} {:>6} {:>6} {:>6} {:>10} {:>8}", "configurazione", "nDCG@10", "MRR", "P@5", "R@10", "riordinate", "ms");
    for v in &run.variants {
        let a = v.avg;
        println!("{:<28} {:>8.3} {:>6.3} {:>6.3} {:>6.3} {:>10} {:>8.0}", cut(&v.name, 28), a.ndcg, a.mrr, a.p5, a.recall, v.reranked, v.ms);
        if !v.overrides.is_empty() {
            println!("  {}", v.overrides);
        }
        // nDCG medio per tipo di ricerca: siti precisi e informazioni.
        let by_kind = |k: &str| Scores::mean(v.queries.iter().filter(|q| q.kind == k).filter_map(|q| q.scores.as_ref())).ndcg;
        println!("  nDCG@10 siti precisi {:.3} · informazioni {:.3}", by_kind("nav"), by_kind("info"));
    }
    // nDCG di ogni ricerca: la prima configurazione e le differenze delle altre.
    print!("\n{:<40} {:>4} {:>7}", "ricerca (nDCG@10)", "", cut(&first.name, 7));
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
    show(&format!("Le 5 migliori, in ordine alfabetico a parità ({perfect} a 1.000)"), &judged[..judged.len().min(5)]);
    let worst: Vec<&QueryRun> = judged.iter().rev().take(5).copied().collect();
    show("Le 5 peggiori", &worst);
    let none: Vec<&QueryRun> = first.queries.iter().filter(|q| q.scores.is_none()).collect();
    if !none.is_empty() {
        println!("\nSenza risposta attesa nell'indice (primo risultato):");
        for q in none {
            println!("  {} ({}) → {}", q.text, q.lang, q.hits.first().map_or("nessun risultato", |(u, _)| u.as_str()));
        }
    }
    if !run.missing.is_empty() {
        println!("\nRisultati attesi che non sono nell'indice:");
        for (q, e) in &run.missing {
            println!("  {q}: {e}");
        }
    }
}
