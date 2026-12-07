// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Panoramica: indice, archivio del crawler, esecuzioni, lingue, pesi attivi,
//! tracker e qualità dei testi.

use super::data::{self, Counts};
use super::format::{bytes, date, dec, duration, int, time};
use super::layout::{bar_row, shell, task_error};
use super::ui::{self, Ui};
use super::{dir_size, AdminState};
use crate::i18n::L;
use crate::index::{BuildInfo, BUILD_INFO};
use crate::search::Engine;
use crate::settings::Settings;
use crate::web::esc;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Html;
use std::sync::Arc;

fn figure(value: &str, label: &str) -> String {
    format!(r#"<div><b>{value}</b><span>{label}</span></div>"#)
}

fn build_info(state: &AdminState) -> Option<BuildInfo> {
    let text = std::fs::read_to_string(state.ctx.data.join("index").join(BUILD_INFO)).ok()?;
    serde_json::from_str(&text).ok()
}

fn archive_section(l: L, c: &Counts) -> String {
    let max = [c.stored, c.skipped, c.duplicate, c.queued, c.offline].into_iter().max().unwrap_or(1).max(1) as u64;
    let n = |v: i64| int(v as u64, l);
    // Le pagine dei pacchetti offline non sono lavoro del crawler: barra a parte, sotto le altre.
    let offline = if c.offline > 0 {
        format!(
            r#"<p class="sub">{}</p><div class="bars">{}</div>"#,
            l.t("admin.overview.offline_sub"),
            bar_row(l, l.t("admin.overview.bar_offline"), c.offline as u64, max, false)
        )
    } else {
        String::new()
    };
    format!(
        r#"<section class="card"><h2>{}</h2>
<p class="sub">{}</p>
<div class="bars">{}{}{}{}</div>{offline}</section>"#,
        l.t("admin.overview.archive_title"),
        l.f(
            "admin.overview.archive_sub",
            &[("urls", &n(c.discovered)), ("hosts", &n(c.hosts)), ("links", &n(c.links)), ("dated", &n(c.dated))]
        ),
        bar_row(l, l.t("admin.overview.bar_stored"), c.stored as u64, max, true),
        bar_row(l, l.t("admin.overview.bar_queued"), c.queued as u64, max, false),
        bar_row(l, l.t("admin.overview.bar_skipped"), c.skipped as u64, max, false),
        bar_row(l, l.t("admin.overview.bar_duplicate"), c.duplicate as u64, max, false),
    )
}

fn runs_section(l: L, runs: &[data::Run]) -> String {
    let title = l.t("admin.overview.runs_title");
    if runs.is_empty() {
        return format!(r#"<section class="card"><h2>{title}</h2><p class="sub">{}</p></section>"#, l.t("admin.overview.runs_none"));
    }
    let mut rows = String::new();
    for r in runs {
        let dur = r.ended.map(|e| duration(e - r.started)).unwrap_or_else(|| l.t("admin.overview.running").into());
        rows.push_str(&format!(
            r#"<tr><td>{}</td><td><span class="st st-{}">{}</span></td><td class="n">+{}</td><td class="n">{}</td><td class="n">{}</td><td>{}</td></tr>"#,
            time(r.started, l),
            esc(&r.status.replace(' ', "-")),
            esc(&ui::stored(l, "run", &r.status)),
            int((r.pages_end - r.pages_start).max(0) as u64, l),
            int(r.pages_end as u64, l),
            int(r.errors as u64, l),
            dur
        ));
    }
    let th = |k: &str| l.t(&format!("admin.overview.th_{k}"));
    format!(
        r#"<section class="card wide"><h2>{title}</h2><div class="scroll"><table class="grid">
<thead><tr><th>{}</th><th>{}</th><th class="n">{}</th><th class="n">{}</th><th class="n">{}</th><th>{}</th></tr></thead>
<tbody>{rows}</tbody></table></div></section>"#,
        th("start"),
        th("status"),
        th("new"),
        th("total"),
        th("errors"),
        th("duration")
    )
}

fn days_section(l: L, days: &[(String, i64)]) -> String {
    let max = days.iter().map(|(_, n)| *n).max().unwrap_or(1) as u64;
    let rows: String = days.iter().map(|(d, n)| bar_row(l, &esc(d), *n as u64, max, false)).collect();
    format!(r#"<section class="card"><h2>{}</h2><div class="bars">{rows}</div></section>"#, l.t("admin.overview.days_title"))
}

fn langs_section(l: L, langs: &[(String, u32)], total: u64) -> String {
    let max = langs.first().map(|(_, n)| *n).unwrap_or(1) as u64;
    let rows: String = langs
        .iter()
        .take(12)
        .enumerate()
        .map(|(i, (c, n))| bar_row(l, &format!("{} <small>{}</small>", esc(&ui::lang_name(l, c)), esc(c)), *n as u64, max, i == 0))
        .collect();
    let others = langs.len().saturating_sub(12);
    format!(
        r#"<section class="card"><h2>{}</h2><p class="sub">{}{}</p><div class="bars">{rows}</div></section>"#,
        l.t("admin.overview.langs_title"),
        l.f("admin.overview.langs_sub", &[("langs", &langs.len()), ("pages", &int(total, l))]),
        if others > 0 { l.f("admin.overview.langs_others", &[("n", &others)]) } else { String::new() }
    )
}

/// Spazio su disco: dati divisi per parte, cartelle in più, spazio libero.
fn disk_section(l: L, d: &super::disk::Disk) -> String {
    let max = d.parts.iter().chain(&d.extra).map(|i| i.bytes).max().unwrap_or(1).max(1);
    let row = |i: &super::disk::Item| {
        let label = if i.label_is_key { l.t(&i.key).to_string() } else { esc(&i.key) };
        let pct = (i.bytes as f64 / max as f64 * 100.0).round() as u32;
        format!(r#"<tr><td>{label}</td><td class="num">{}</td><td class="bar"><span style="width:{pct}%"></span></td></tr>"#, bytes(i.bytes, l))
    };
    let mut rows: String = d.parts.iter().map(row).collect();
    rows.push_str(&format!(r#"<tr class="tot"><td>{}</td><td class="num">{}</td><td></td></tr>"#, l.t("admin.disk.data"), bytes(d.data, l)));
    for i in &d.extra {
        rows.push_str(&row(i));
    }
    let free = d.free.map(|(f, t)| format!(r#"<p class="sub">{}</p>"#, l.f("admin.disk.free", &[("free", &bytes(f, l)), ("total", &bytes(t, l))]))).unwrap_or_default();
    format!(r#"<section class="card"><h2>{}</h2><table class="tbl disk">{rows}</table>{free}</section>"#, l.t("admin.disk.title"))
}

pub async fn page(State(state): State<Arc<AdminState>>, headers: HeaderMap) -> Html<String> {
    let ui = Ui::from(&headers);
    let l = ui.l;
    let st = state.clone();
    let body = tokio::task::spawn_blocking(move || render(&st, l)).await.unwrap_or_else(|e| task_error(l, e));
    shell(&ui, l.t("admin.nav.overview"), "/", &body, None)
}

/// Cifre in testa e scheda dell'ultima indicizzazione.
fn index_cards(state: &AdminState, l: L, e: &Engine, counts: &Counts) -> String {
    let s = e.stats();
    let build = build_info(state).unwrap_or_default();
    let index_size = dir_size(&state.ctx.data.join("index"));
    let (boosted, excluded) = Settings::open_existing(&state.ctx.data)
        .ok()
        .flatten()
        .and_then(|s| s.boosts().ok())
        .map(|b| (b.iter().filter(|x| x.weight > 0.0).count(), b.iter().filter(|x| x.weight <= 0.0).count()))
        .unwrap_or((0, 0));
    let t = |k: &str| l.t(&format!("admin.overview.{k}"));
    let mut h = format!(
        r#"<h1>{}</h1><div class="figs">{}{}{}{}{}{}</div>"#,
        l.f("admin.overview.h1", &[("docs", &int(s.docs, l)), ("hosts", &int(s.hosts as u64, l)), ("langs", &s.langs.len())]),
        figure(&int(s.docs, l), t("fig_docs")),
        figure(&int(s.hosts as u64, l), t("fig_hosts")),
        figure(&bytes(index_size, l), t("fig_size")),
        figure(&int(s.vocabulary as u64, l), t("fig_vocab")),
        figure(&int(counts.queued as u64, l), t("fig_queued")),
        figure(&format!("{boosted} / {excluded}"), t("fig_boosts")),
    );
    // Senza password l'amministrazione è sicura solo in locale: lo si ricorda.
    if super::auth::stored(&state.ctx.data).is_none() {
        h.push_str(&format!(r#"<p class="flash warn" role="status">{}</p>"#, crate::web::esc(l.t("admin.auth.nopass"))));
    }
    h.push_str(r#"<div class="cards">"#);
    let kv = [
        ("built", time(build.built_at, l)),
        ("duration", format!("{} s", dec(build.seconds, 1, l))),
        ("archived", int(build.archived as u64, l)),
        ("near_dups", int(build.duplicates as u64, l)),
        ("links", int(build.links as u64, l)),
        ("segments", e.segments().to_string()),
        ("dated", int(s.dated, l)),
        ("vectors", int(e.semantic_vectors() as u64, l)),
    ];
    let dl: String = kv.iter().map(|(k, v)| format!("<dt>{}</dt><dd>{v}</dd>", t(&format!("kv_{k}")))).collect();
    h.push_str(&format!(r#"<section class="card"><h2>{}</h2><dl class="kv">{dl}</dl></section>"#, t("last_title")));
    h.push_str(&archive_section(l, counts));
    h.push_str(&langs_section(l, &s.langs, s.docs));
    h
}

/// Avviso di mappe più recenti (dall'ultimo controllo giornaliero, maps::updates).
fn map_updates(state: &AdminState, l: L) -> String {
    if !crate::config::current().maps.update_check {
        return String::new();
    }
    let Some(rep) = crate::maps::updates::load(&state.ctx.data).filter(|r| !r.items.is_empty()) else { return String::new() };
    let mut items = String::new();
    for u in &rep.items {
        let (local, remote) = if u.kind == "ortho" { (u.local.to_string(), u.remote.to_string()) } else { (date(u.local, l), date(u.remote, l)) };
        let pkg = if u.package.is_empty() { String::new() } else { l.t(&format!("country.{}", u.package)).to_string() };
        items.push_str(&format!("<li>{}</li>", esc(&l.f(&format!("admin.updates.{}", u.kind), &[("pkg", &pkg), ("local", &local), ("remote", &remote)]))));
    }
    format!(
        r#"<div class="flash ok"><b>{}</b><ul>{items}</ul><p>{} <a href="/lavori">{}</a> · <span class="muted small">{}</span></p></div>"#,
        l.t("admin.updates.title"),
        esc(&l.f("admin.updates.action", &[("page", &l.t("admin.nav.jobs")), ("card", &l.t("admin.maps.title")), ("check", &l.t("admin.maps.refresh"))])),
        l.t("admin.maps.title"),
        esc(&l.f("admin.updates.checked", &[("time", &time(rep.checked_at, l))])),
    )
}

fn render(state: &AdminState, l: L) -> String {
    let engine = state.engine();
    let conn = data::open_ro(&state.crawl_db()).ok().flatten();
    // Conteggi dall'ultima fotografia (stats_cache); la prima volta si calcolano qui.
    let snap = state.stats.get();
    let counts = match &snap {
        Some(s) => s.counts.clone(),
        None => conn.as_ref().and_then(|c| data::counts(c).ok()).unwrap_or_default(),
    };
    let runs = conn.as_ref().and_then(|c| data::runs(c, 8).ok()).unwrap_or_default();
    let days = match &snap {
        Some(s) => s.per_day.clone(),
        None => conn.as_ref().and_then(|c| data::pages_per_day(c, 14).ok()).unwrap_or_default(),
    };

    let mut h = String::new();
    h.push_str(&map_updates(state, l));
    if let Some(s) = &snap {
        h.push_str(&format!(r#"<p class="sub">{}</p>"#, l.f("admin.overview.snapshot", &[("time", &time(s.at, l))])));
    }
    if let Some(job) = state.jobs.lock().unwrap().running_label() {
        h.push_str(&format!(
            r#"<p class="flash ok">{} · <a href="/lavori">{}</a></p>"#,
            esc(&l.f("admin.overview.running_job", &[("job", &l.t(&format!("admin.job.{job}")))])),
            l.t("admin.overview.follow")
        ));
    }
    match &engine {
        Some(e) => h.push_str(&index_cards(state, l, e, &counts)),
        None => {
            h.push_str(&format!(r#"<h1>{}</h1><div class="cards">"#, l.t("admin.overview.no_index")));
            h.push_str(&archive_section(l, &counts));
        }
    }
    if let Some(s) = &snap {
        h.push_str(&disk_section(l, &s.disk));
        h.push_str(&super::trackers_card::card(l, &s.trackers, counts.stored));
    }
    if let Some(e) = &engine {
        // Mediane delle lingue più presenti (quelle che ne hanno una loro).
        let langs: Vec<(String, f32)> = e.stats().langs.iter().take(8).filter_map(|(c, _)| Some((c.clone(), e.quality_median(c)?))).collect();
        h.push_str(&super::quality_card::card(l, e.quality_stats(), e.stats().docs, &langs));
    }
    h.push_str(&days_section(l, &days));
    h.push_str(&runs_section(l, &runs));
    h.push_str("</div>");
    h
}
