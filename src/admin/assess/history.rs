// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Esecuzioni salvate: tabella delle medie e confronto ricerca per ricerca fra
//! due configurazioni scelte (anche della stessa esecuzione).

use super::PATH;
use crate::admin::format::{dec, time};
use crate::eval::metrics::Scores;
use crate::eval::runs::{self, QueryRun, Run, VariantRun};
use crate::i18n::L;
use crate::web::esc;
use std::collections::HashMap;
use std::path::Path;

/// Esecuzioni lette per la tabella e per i menu del confronto.
const SHOWN: usize = 12;

fn t(l: L, k: &str) -> &'static str {
    l.t(&format!("admin.assess.{k}"))
}

fn num(v: f64, l: L) -> String {
    dec(v, 3, l)
}

/// Differenza con il segno e il colore (verde se migliora).
fn delta(d: f64, l: L) -> String {
    if d.abs() < 0.0005 {
        return r#"<td class="n muted">=</td>"#.into();
    }
    let (cls, sign) = if d > 0.0 { ("delta-up", "+") } else { ("delta-down", "−") };
    format!(r#"<td class="n {cls}">{sign}{}</td>"#, num(d.abs(), l))
}

/// Etichetta di una configurazione di un'esecuzione: "6 dic 2026, 11:15 · base".
fn label(l: L, run: &Run, v: &VariantRun) -> String {
    format!("{} · {}", time(run.started, l), v.name)
}

fn averages_card(l: L, loaded: &[(String, Run)]) -> String {
    let mut rows = String::new();
    for (_, run) in loaded {
        for (i, v) in run.variants.iter().enumerate() {
            let a = v.avg;
            let when = if i == 0 { time(run.started, l) } else { String::new() };
            let over = if v.overrides.is_empty() { String::new() } else { format!(r#"<br><code class="small">{}</code>"#, esc(&v.overrides)) };
            rows.push_str(&format!(
                r#"<tr><td>{when}</td><td>{}{over}</td><td class="n">{}</td><td class="n">{}</td><td class="n">{}</td><td class="n">{}</td><td class="n">{}/{}</td><td class="n">{}</td><td class="n">{:.0}</td></tr>"#,
                esc(&v.name),
                num(a.ndcg, l),
                num(a.mrr, l),
                num(a.p5, l),
                num(a.recall, l),
                v.judged,
                v.queries.len(),
                v.reranked,
                v.ms
            ));
        }
    }
    let missing = match loaded.first() {
        Some((_, run)) if !run.missing.is_empty() => {
            let items: String = run.missing.iter().map(|(q, e)| format!("<li>{} — <code>{}</code></li>", esc(q), esc(e))).collect();
            format!(r#"<details class="small"><summary>{}</summary><ul>{items}</ul></details>"#, esc(&l.f("admin.assess.missing", &[("n", &run.missing.len())])))
        }
        _ => String::new(),
    };
    format!(
        r#"<section class="card wide"><h2>{}</h2><p class="sub">{}</p>{missing}<div class="scroll"><table class="grid"><thead><tr><th>{}</th><th>{}</th><th class="n">nDCG@10</th><th class="n">MRR</th><th class="n">P@5</th><th class="n">R@10</th><th class="n">{}</th><th class="n">{}</th><th class="n">ms</th></tr></thead><tbody>{rows}</tbody></table></div></section>"#,
        t(l, "runs_title"),
        t(l, "metrics_help"),
        t(l, "th_when"),
        t(l, "th_variant"),
        t(l, "th_queries"),
        t(l, "th_reranked"),
    )
}

/// "file.json:2" → (file, indice), se il file è fra quelli caricati o si può leggere.
fn pick<'a>(data: &Path, sel: Option<&str>, loaded: &'a mut Vec<(String, Run)>) -> Option<(usize, usize)> {
    let (name, idx) = sel?.rsplit_once(':')?;
    let idx: usize = idx.parse().ok()?;
    let pos = match loaded.iter().position(|(n, _)| n == name) {
        Some(p) => p,
        None => {
            let run = runs::load(data, name).ok()?;
            loaded.push((name.to_string(), run));
            loaded.len() - 1
        }
    };
    (idx < loaded[pos].1.variants.len()).then_some((pos, idx))
}

fn select(l: L, name: &str, loaded: &[(String, Run)], chosen: (usize, usize)) -> String {
    let mut h = format!(r#"<select name="{name}" id="cmp-{name}">"#);
    for (p, (file, run)) in loaded.iter().enumerate() {
        for (i, v) in run.variants.iter().enumerate() {
            let on = if (p, i) == chosen { " selected" } else { "" };
            h.push_str(&format!(r#"<option value="{}:{i}"{on}>{}</option>"#, esc(file), esc(&label(l, run, v))));
        }
    }
    h + "</select>"
}

fn compare_card(l: L, loaded: &[(String, Run)], a: (usize, usize), b: (usize, usize)) -> String {
    let va = &loaded[a.0].1.variants[a.1];
    let vb = &loaded[b.0].1.variants[b.1];
    let by_id: HashMap<&str, &QueryRun> = va.queries.iter().map(|q| (q.id.as_str(), q)).collect();
    // Ricerche valutate in entrambe, dalla più peggiorata; poi le altre.
    let mut both: Vec<(&QueryRun, &QueryRun, Scores, Scores)> = Vec::new();
    let mut other = 0;
    for qb in &vb.queries {
        match (by_id.get(qb.id.as_str()).and_then(|qa| qa.scores.map(|s| (*qa, s))), qb.scores) {
            (Some((qa, sa)), Some(sb)) => both.push((qa, qb, sa, sb)),
            _ => other += 1,
        }
    }
    both.sort_by(|x, y| (x.3.ndcg - x.2.ndcg).total_cmp(&(y.3.ndcg - y.2.ndcg)).then(x.1.text.cmp(&y.1.text)));
    let ma = Scores::mean(both.iter().map(|x| &x.2));
    let mb = Scores::mean(both.iter().map(|x| &x.3));
    let mut rows = format!(
        r#"<tr><th>{}</th><td></td><td class="n">{}</td><td class="n">{}</td>{}<td class="n">{}</td><td class="n">{}</td>{}<td></td></tr>"#,
        t(l, "avg_row"),
        num(ma.ndcg, l),
        num(mb.ndcg, l),
        delta(mb.ndcg - ma.ndcg, l),
        num(ma.mrr, l),
        num(mb.mrr, l),
        delta(mb.mrr - ma.mrr, l)
    );
    for (_, qb, sa, sb) in &both {
        let first = qb
            .hits
            .first()
            .map(|(u, g)| format!(r#"<a href="{0}" rel="noreferrer">{0}</a> <span class="muted">[{g}]</span>"#, esc(u)))
            .unwrap_or_else(|| t(l, "no_results").to_string());
        rows.push_str(&format!(
            r#"<tr><td><a href="{PATH}?q={}#modifica">{}</a></td><td>{}</td><td class="n">{}</td><td class="n">{}</td>{}<td class="n">{}</td><td class="n">{}</td>{}<td class="small">{first}</td></tr>"#,
            url::form_urlencoded::byte_serialize(qb.id.as_bytes()).collect::<String>(),
            esc(&qb.text),
            esc(&qb.lang),
            num(sa.ndcg, l),
            num(sb.ndcg, l),
            delta(sb.ndcg - sa.ndcg, l),
            num(sa.mrr, l),
            num(sb.mrr, l),
            delta(sb.mrr - sa.mrr, l),
        ));
    }
    let note = if other > 0 { format!(r#"<p class="muted small">{}</p>"#, esc(&l.f("admin.assess.not_compared", &[("n", &other)]))) } else { String::new() };
    format!(
        r#"<section class="card wide" id="confronto"><h2>{}</h2>
<form class="inline-form" method="get" action="{PATH}#confronto"><label for="cmp-a">A</label>{}<label for="cmp-b">B</label>{}<button class="btn" type="submit">{}</button></form>
<div class="scroll"><table class="grid"><thead><tr><th>{}</th><th>{}</th><th class="n">nDCG A</th><th class="n">nDCG B</th><th class="n">Δ</th><th class="n">MRR A</th><th class="n">MRR B</th><th class="n">Δ</th><th>{}</th></tr></thead><tbody>{rows}</tbody></table></div>{note}</section>"#,
        t(l, "compare_title"),
        select(l, "a", loaded, a),
        select(l, "b", loaded, b),
        t(l, "compare_go"),
        t(l, "th_query"),
        t(l, "th_lang"),
        t(l, "th_first"),
    )
}

/// Le medie delle ultime esecuzioni e il confronto fra `a` e `b` (predefiniti:
/// le prime due configurazioni dell'ultima esecuzione, o le ultime due esecuzioni).
pub fn cards(data: &Path, l: L, a: Option<&str>, b: Option<&str>) -> String {
    let mut loaded: Vec<(String, Run)> = runs::list(data).into_iter().take(SHOWN).filter_map(|n| runs::load(data, &n).ok().map(|r| (n, r))).collect();
    loaded.retain(|(_, r)| !r.variants.is_empty());
    if loaded.is_empty() {
        return format!(r#"<section class="card wide"><h2>{}</h2><p class="sub">{}</p></section>"#, t(l, "runs_title"), t(l, "runs_none"));
    }
    let mut h = averages_card(l, &loaded);
    let several = loaded[0].1.variants.len() > 1;
    let default_b = if several { (0, 1) } else { (0, 0) };
    let default_a = if several || loaded.len() == 1 { (0, 0) } else { (1, 0) };
    let pa = pick(data, a, &mut loaded).unwrap_or(default_a);
    let pb = pick(data, b, &mut loaded).unwrap_or(default_b);
    h.push_str(&compare_card(l, &loaded, pa, pb));
    h
}
