// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Pagina dei lavori: quelli in corso, i pulsanti per avviarne, la cronologia.

use super::{now, Finished, Running, Then};
use crate::admin::format::{duration, int, time};
use crate::admin::layout::{flash, shell, token_field};
use crate::admin::ui::Ui;
use crate::admin::AdminState;
use crate::i18n::L;
use crate::web::esc;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::Html;
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::Arc;

/// "12.345 domini, aggiornata il …" oppure "Lista non ancora scaricata".
fn safesearch_status(l: L, data: &std::path::Path) -> String {
    let path = data.join(crate::index::safesearch::LIST);
    let Ok(meta) = std::fs::metadata(&path) else { return l.t("admin.jobs.safe_none").into() };
    let lines = std::fs::read_to_string(&path).map(|t| t.lines().count()).unwrap_or(0);
    let when = meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
    l.f("admin.jobs.safe_status", &[("n", &int(lines as u64, l)), ("when", &time(when, l))])
}

/// "45.000 regole, aggiornata il …" oppure "lista non ancora scaricata".
fn tracker_status(l: L, data: &std::path::Path) -> String {
    let path = data.join(crate::trackers::LIST);
    let Ok(meta) = std::fs::metadata(&path) else { return l.t("admin.jobs.tracker_none").into() };
    let rules = std::fs::read_to_string(&path).map(|t| t.lines().filter(|x| !x.starts_with('#')).count()).unwrap_or(0);
    let when = meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
    l.f("admin.jobs.tracker_status", &[("n", &int(rules as u64, l)), ("when", &time(when, l))])
}

/// Ultime righe di un registro.
fn tail(path: &PathBuf, lines: usize) -> String {
    let text = std::fs::read(path).map(|b| String::from_utf8_lossy(&b[b.len().saturating_sub(64 * 1024)..]).into_owned());
    let text = text.unwrap_or_default();
    let v: Vec<&str> = text.lines().collect();
    v[v.len().saturating_sub(lines)..].join("\n")
}

#[derive(Deserialize, Default)]
pub struct PageParams {
    ok: Option<String>,
    err: Option<String>,
    /// Filtri del catalogo di Kiwix: lingua (ISO 639-3) e progetto.
    kl: Option<String>,
    kp: Option<String>,
}

fn job_name(l: L, label: &str) -> &'static str {
    l.t(&format!("admin.job.{label}"))
}

/// Riquadro di un lavoro in corso, con il registro e il pulsante per fermarlo.
fn running_card(state: &AdminState, l: L, r: &Running, lane: &str) -> String {
    let then = match r.then {
        Then::Index => format!(" · {}", l.t("admin.jobs.then_index")),
        Then::Vectors => format!(" · {}", l.t("admin.jobs.then_vectors")),
        Then::IndexAdd => format!(" · {}", l.t("admin.jobs.then_index_add")),
        Then::Nothing => String::new(),
    };
    let sub = l.f(
        "admin.jobs.running_sub",
        &[("when", &time(r.started, l)), ("dur", &duration(now() - r.started)), ("pid", &r.child.id())],
    );
    format!(
        r#"<section class="card wide"><h2>{}</h2><p class="sub">{sub}{then}</p>
<form method="post" action="/lavori/ferma">{}<input type="hidden" name="lane" value="{lane}"><button class="btn danger" type="submit">{}</button></form>
<pre class="log">{}</pre></section>"#,
        esc(&l.f("admin.jobs.running_title", &[("job", &job_name(l, r.label))])),
        token_field(state),
        l.t("admin.jobs.stop"),
        esc(&tail(&r.log, 40))
    )
}

/// Pulsanti per avviare i lavori della corsia principale.
fn start_cards(state: &AdminState, l: L) -> String {
    let cfg = crate::config::current();
    let t = |k: &str| l.t(&format!("admin.jobs.{k}"));
    let max = int(cfg.crawl.max_pages as u64, l);
    let coll = if cfg.import.collection.is_empty() { t("coll_latest").to_string() } else { esc(&cfg.import.collection) };
    format!(
        r#"<div class="cards"><section class="card"><h2>{}</h2>
<form class="stack-form" method="post" action="/lavori/avvia">{tok}<input type="hidden" name="kind" value="crawl">
<label for="max_pages">{}</label><input id="max_pages" name="max_pages" type="number" min="1" max="100000000" placeholder="{max}">
<label for="favor">{}</label><input id="favor" name="favor" type="text" placeholder="it, fr">
<label class="check"><input type="checkbox" name="then_index" value="1" checked> {then}</label>
<button class="btn primary" type="submit">{}</button></form>
<p class="sub">{}</p></section>
<section class="card"><h2>{}</h2><p class="sub">{}</p>
<form method="post" action="/lavori/avvia">{tok}<input type="hidden" name="kind" value="importa"><label class="check"><input type="checkbox" name="then_index" value="1" checked> {then}</label><button class="btn primary" type="submit">{}</button></form></section>
<section class="card"><h2>{}</h2><p class="sub">{}</p>
<form method="post" action="/lavori/avvia">{tok}<input type="hidden" name="kind" value="index"><button class="btn primary" type="submit">{}</button></form></section>
<section class="card"><h2>{}</h2><p class="sub">{}</p>
<form method="post" action="/lavori/avvia">{tok}<input type="hidden" name="kind" value="liste"><button class="btn" type="submit">{}</button></form></section></div>"#,
        t("crawl_title"),
        l.f("admin.jobs.max_pages_label", &[("max", &max)]),
        t("favor_label"),
        t("crawl_start"),
        t("crawl_sub"),
        t("import_title"),
        l.f("admin.jobs.import_sub", &[("files", &cfg.import.max_files), ("coll", &coll), ("max", &max)]),
        t("import_start"),
        t("index_title"),
        t("index_sub"),
        t("index_start"),
        t("lists_title"),
        l.f("admin.jobs.lists_sub", &[("status", &safesearch_status(l, &state.ctx.data)), ("trackers", &tracker_status(l, &state.ctx.data))]),
        t("lists_start"),
        tok = token_field(state),
        then = t("then_index_check"),
    )
}

/// Corsia in background: stato dei vettori semantici.
fn vectors_card(state: &AdminState, l: L) -> String {
    let path = state.ctx.data.join(crate::semantic::vectors::FILE);
    let have = std::fs::metadata(&path).map(|m| m.len().saturating_sub(8) / (20 + crate::semantic::embed::DIM as u64)).unwrap_or(0);
    let docs = state.engine().map(|e| e.stats().docs).unwrap_or(0);
    let model = crate::semantic::download::is_present(&state.ctx.data);
    let action = if !model {
        l.t("admin.jobs.vectors_no_model").to_string()
    } else {
        format!(
            r#"<form method="post" action="/lavori/avvia">{}<input type="hidden" name="kind" value="vettori"><button class="btn" type="submit">{}</button></form>"#,
            token_field(state),
            l.t("admin.jobs.vectors_start")
        )
    };
    format!(
        r#"<section class="card wide"><h2>{}</h2><p class="sub">{}</p>{action}</section>"#,
        l.t("admin.jobs.vectors_title"),
        l.f("admin.jobs.vectors_sub", &[("have", &int(have, l)), ("docs", &int(docs as u64, l))])
    )
}

/// Corsia in background: vettori delle immagini, per cercarle per contenuto.
fn images_card(state: &AdminState, l: L) -> String {
    let t = |k: &str| l.t(&format!("admin.jobs.{k}"));
    let cfg = crate::config::current();
    let data = &state.ctx.data;
    // Solo i conteggi del file: non serve leggere i vettori.
    let status = match crate::vision::store::Store::counts(data) {
        Some((n, failed)) => {
            let when = std::fs::metadata(data.join(crate::vision::store::FILE)).and_then(|m| m.modified()).ok();
            let when = when.and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            l.f("admin.jobs.images_status", &[("n", &int(n as u64, l)), ("failed", &int(failed as u64, l)), ("when", &time(when, l))])
        }
        None => t("images_none").to_string(),
    };
    let action = if !cfg.images.enabled {
        t("images_off").to_string()
    } else if !crate::vision::model::is_present(data, &cfg.images.model) {
        t("images_no_model").to_string()
    } else {
        format!(
            r#"<form method="post" action="/lavori/avvia">{}<input type="hidden" name="kind" value="immagini"><button class="btn" type="submit">{}</button></form>"#,
            token_field(state),
            t("images_start")
        )
    };
    format!(
        r#"<section class="card wide"><h2>{}</h2><p class="sub">{status}. {}</p>{action}</section>"#,
        t("images_title"),
        l.f("admin.jobs.images_sub", &[("max", &int(cfg.images.max_per_run as u64, l))])
    )
}

/// Corsia in background: punteggi di qualità dei testi (dai vettori, pochi secondi).
fn quality_card(state: &AdminState, l: L) -> String {
    let t = |k: &str| l.t(&format!("admin.jobs.{k}"));
    let data = &state.ctx.data;
    let status = match crate::quality::Scores::load(data).ok().flatten() {
        Some(s) => {
            let when = std::fs::metadata(data.join(crate::quality::file::FILE)).and_then(|m| m.modified()).ok();
            let when = when.and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
            l.f("admin.jobs.quality_status", &[("n", &int(s.len() as u64, l)), ("median", &crate::admin::format::dec(s.median as f64, 2, l)), ("when", &time(when, l))])
        }
        None => t("quality_none").to_string(),
    };
    let action = if !crate::config::current().quality.enabled {
        t("quality_off").to_string()
    } else if !data.join(crate::semantic::vectors::FILE).is_file() {
        t("quality_no_vectors").to_string()
    } else {
        format!(
            r#"<form method="post" action="/lavori/avvia">{}<input type="hidden" name="kind" value="qualita"><button class="btn" type="submit">{}</button></form>"#,
            token_field(state),
            t("quality_start")
        )
    };
    format!(r#"<section class="card wide"><h2>{}</h2><p class="sub">{status}. {}</p>{action}</section>"#, t("quality_title"), t("quality_sub"))
}

/// Cronologia dei lavori di questa sessione, con le ultime righe dell'ultimo registro.
fn history_card(l: L, history: &[Finished]) -> String {
    let t = |k: &str| l.t(&format!("admin.jobs.{k}"));
    let mut rows = String::new();
    for f in history {
        rows.push_str(&format!(
            r#"<tr><td>{}</td><td>{}</td><td>{}</td><td><span class="st st-{}">{}</span></td></tr>"#,
            esc(job_name(l, f.label)),
            time(f.started, l),
            duration(f.ended - f.started),
            if f.ok { "finito" } else { "errore" },
            if f.ok { t("ok") } else { t("failed") }
        ));
    }
    let last = &history[0];
    format!(
        r#"<section class="card wide"><h2>{}</h2><div class="scroll"><table class="grid"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th></tr></thead><tbody>{rows}</tbody></table></div>
<h3>{}</h3><pre class="log">{}</pre></section>"#,
        t("history_title"),
        t("th_job"),
        t("th_start"),
        t("th_duration"),
        t("th_result"),
        esc(&l.f("admin.jobs.log_title", &[("job", &job_name(l, last.label))])),
        esc(&tail(&last.log, 25))
    )
}

pub async fn page(State(state): State<Arc<AdminState>>, headers: HeaderMap, Query(p): Query<PageParams>) -> Html<String> {
    let ui = Ui::from(&headers);
    let l = ui.l;
    let mut jobs = state.jobs.lock().unwrap();
    jobs.poll(&state.ctx);
    let title = l.t("admin.nav.jobs");
    let mut h = format!("<h1>{title}</h1>{}", flash(l, p.ok.as_deref(), p.err.as_deref()));
    let refresh = (jobs.main.is_some() || jobs.background.is_some()).then_some(5);
    match &jobs.main {
        Some(r) => h.push_str(&running_card(&state, l, r, "main")),
        None => h.push_str(&start_cards(&state, l)),
    }
    match &jobs.background {
        Some(r) => h.push_str(&running_card(&state, l, r, "bg")),
        None => {
            h.push_str(&vectors_card(&state, l));
            h.push_str(&images_card(&state, l));
            h.push_str(&quality_card(&state, l));
        }
    }
    h.push_str(&crate::admin::schedule_card::card(&state, l));
    h.push_str(&crate::admin::maps_card::card(&state, l, jobs.background.is_some()));
    h.push_str(&crate::admin::backup_card::card(&state, l, jobs.main.is_some(), jobs.background.is_some()));
    h.push_str(&crate::admin::kiwix_card::card(&state, l, jobs.main.is_some(), p.kl.as_deref(), p.kp.as_deref()));
    if !jobs.history.is_empty() {
        h.push_str(&history_card(l, &jobs.history));
    }
    shell(&ui, title, "/lavori", &h, refresh)
}
