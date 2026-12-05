//! Panoramica: indice, archivio del crawler, esecuzioni, lingue, pesi attivi.

use super::data::{self, Counts};
use super::layout::{bar_row, fmt_bytes, fmt_duration, fmt_time, shell};
use super::{dir_size, AdminState};
use crate::index::{BuildInfo, BUILD_INFO};
use crate::settings::Settings;
use crate::text::lang_name;
use crate::web::{esc, fmt_int};
use axum::extract::State;
use axum::response::Html;
use std::sync::Arc;

fn figure(value: &str, label: &str) -> String {
    format!(r#"<div><b>{value}</b><span>{label}</span></div>"#)
}

fn build_info(state: &AdminState) -> Option<BuildInfo> {
    let text = std::fs::read_to_string(state.ctx.data.join("index").join(BUILD_INFO)).ok()?;
    serde_json::from_str(&text).ok()
}

fn archive_section(c: &Counts) -> String {
    let max = [c.stored, c.skipped, c.duplicate, c.queued].into_iter().max().unwrap_or(1).max(1) as u64;
    format!(
        r#"<section class="card"><h2>Archivio del crawler</h2>
<p class="sub">{} URL scoperti su {} siti · {} link fra pagine · {} pagine con data di pubblicazione</p>
<div class="bars">{}{}{}{}</div></section>"#,
        fmt_int(c.discovered as u64),
        fmt_int(c.hosts as u64),
        fmt_int(c.links as u64),
        fmt_int(c.dated as u64),
        bar_row("archiviate", c.stored as u64, max, true),
        bar_row("in coda", c.queued as u64, max, false),
        bar_row("scartate o in errore", c.skipped as u64, max, false),
        bar_row("duplicate", c.duplicate as u64, max, false),
    )
}

fn runs_section(runs: &[data::Run]) -> String {
    if runs.is_empty() {
        return r#"<section class="card"><h2>Esecuzioni del crawler</h2><p class="sub">Nessuna esecuzione registrata.</p></section>"#.into();
    }
    let mut rows = String::new();
    for r in runs {
        let dur = r.ended.map(|e| fmt_duration(e - r.started)).unwrap_or_else(|| "in corso".into());
        rows.push_str(&format!(
            r#"<tr><td>{}</td><td><span class="st st-{}">{}</span></td><td class="n">+{}</td><td class="n">{}</td><td class="n">{}</td><td>{}</td></tr>"#,
            fmt_time(r.started),
            esc(&r.status.replace(' ', "-")),
            esc(&r.status),
            fmt_int((r.pages_end - r.pages_start).max(0) as u64),
            fmt_int(r.pages_end as u64),
            fmt_int(r.errors as u64),
            dur
        ));
    }
    format!(
        r#"<section class="card wide"><h2>Esecuzioni del crawler</h2><div class="scroll"><table class="grid">
<thead><tr><th>Avvio</th><th>Stato</th><th class="n">Nuove</th><th class="n">Totale</th><th class="n">Errori</th><th>Durata</th></tr></thead>
<tbody>{rows}</tbody></table></div></section>"#
    )
}

fn days_section(days: &[(String, i64)]) -> String {
    let max = days.iter().map(|(_, n)| *n).max().unwrap_or(1) as u64;
    let rows: String = days.iter().map(|(d, n)| bar_row(&esc(d), *n as u64, max, false)).collect();
    format!(r#"<section class="card"><h2>Pagine archiviate per giorno</h2><div class="bars">{rows}</div></section>"#)
}

fn langs_section(langs: &[(String, u32)], total: u64) -> String {
    let max = langs.first().map(|(_, n)| *n).unwrap_or(1) as u64;
    let rows: String = langs
        .iter()
        .take(12)
        .enumerate()
        .map(|(i, (l, n))| bar_row(&format!("{} <small>{}</small>", esc(lang_name(l)), esc(l)), *n as u64, max, i == 0))
        .collect();
    let others = langs.len().saturating_sub(12);
    format!(
        r#"<section class="card"><h2>Lingue nell'indice</h2><p class="sub">{} lingue su {} pagine{}</p><div class="bars">{rows}</div></section>"#,
        langs.len(),
        fmt_int(total),
        if others > 0 { format!(", altre {others} non mostrate") } else { String::new() }
    )
}

pub async fn page(State(state): State<Arc<AdminState>>) -> Html<String> {
    let st = state.clone();
    let body = tokio::task::spawn_blocking(move || render(&st)).await.unwrap_or_else(|e| format!("<p>Errore: {e}</p>"));
    shell("Panoramica", "/", &body, None)
}

fn render(state: &AdminState) -> String {
    let engine = state.engine();
    let conn = data::open_ro(&state.crawl_db()).ok().flatten();
    let counts = conn.as_ref().and_then(|c| data::counts(c).ok()).unwrap_or_default();
    let runs = conn.as_ref().and_then(|c| data::runs(c, 8).ok()).unwrap_or_default();
    let days = conn.as_ref().and_then(|c| data::pages_per_day(c, 14).ok()).unwrap_or_default();
    let build = build_info(state).unwrap_or_default();
    let index_size = dir_size(&state.ctx.data.join("index"));
    let (boosted, excluded) = Settings::open_existing(&state.ctx.data)
        .ok()
        .flatten()
        .and_then(|s| s.boosts().ok())
        .map(|b| (b.iter().filter(|x| x.weight > 0.0).count(), b.iter().filter(|x| x.weight <= 0.0).count()))
        .unwrap_or((0, 0));

    let mut h = String::new();
    if let Some(job) = state.jobs.lock().unwrap().running_label() {
        h.push_str(&format!(r#"<p class="flash ok">In corso: {} · <a href="/lavori">segui il lavoro</a></p>"#, esc(&job)));
    }
    match &engine {
        Some(e) => {
            let s = e.stats();
            h.push_str(&format!(
                r#"<h1>{} pagine nell'indice, da {} siti in {} lingue</h1><div class="figs">{}{}{}{}{}{}</div>"#,
                fmt_int(s.docs),
                fmt_int(s.hosts as u64),
                s.langs.len(),
                figure(&fmt_int(s.docs), "pagine indicizzate"),
                figure(&fmt_int(s.hosts as u64), "siti nell'indice"),
                figure(&fmt_bytes(index_size), "indice su disco"),
                figure(&fmt_int(s.vocabulary as u64), "parole nel vocabolario"),
                figure(&fmt_int(counts.queued as u64), "URL in coda"),
                figure(&format!("{boosted} / {excluded}"), "siti promossi / esclusi"),
            ));
            h.push_str(r#"<div class="cards">"#);
            h.push_str(&format!(
                r#"<section class="card"><h2>Ultima indicizzazione</h2><dl class="kv">
<dt>Costruito</dt><dd>{}</dd><dt>Durata</dt><dd>{}</dd><dt>Pagine archiviate</dt><dd>{}</dd>
<dt>Quasi-duplicati scartati</dt><dd>{}</dd><dt>Link per il PageRank</dt><dd>{}</dd><dt>Segmenti</dt><dd>{}</dd>
<dt>Con data di pubblicazione</dt><dd>{}</dd><dt>Con vettore semantico</dt><dd>{}</dd></dl></section>"#,
                fmt_time(build.built_at),
                format!("{:.1} s", build.seconds).replace('.', ","),
                fmt_int(build.archived as u64),
                fmt_int(build.duplicates as u64),
                fmt_int(build.links as u64),
                e.segments(),
                fmt_int(s.dated),
                fmt_int(e.semantic_vectors() as u64),
            ));
            h.push_str(&archive_section(&counts));
            h.push_str(&langs_section(&s.langs, s.docs));
        }
        None => {
            h.push_str(r#"<h1>Nessun indice</h1><div class="cards">"#);
            h.push_str(&archive_section(&counts));
        }
    }
    h.push_str(&days_section(&days));
    h.push_str(&runs_section(&runs));
    h.push_str("</div>");
    h
}
