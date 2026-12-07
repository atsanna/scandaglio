// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Sites: list with archived and indexed pages, PageRank and weight; detail of a site.

use super::data;
use super::format::{dec, int, time};
use super::layout::{shell, task_error};
use super::ui::{self, Ui};
use super::AdminState;
use crate::i18n::L;
use crate::search::Boosts;
use crate::web::esc;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::Html;
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize)]
pub struct ListParams {
    q: Option<String>,
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn weight_cell(l: L, w: f32) -> String {
    match w {
        w if w <= 0.0 => format!(r#"<span class="st st-esclusa">{}</span>"#, l.t("admin.common.excluded")),
        w if (w - 1.0).abs() < f32::EPSILON => r#"<span class="muted">1</span>"#.into(),
        w => format!(r#"<span class="st st-promosso">× {}</span>"#, format!("{w}").replace('.', l.t("num.decimal"))),
    }
}

pub async fn list(State(state): State<Arc<AdminState>>, headers: HeaderMap, Query(p): Query<ListParams>) -> Html<String> {
    let ui = Ui::from(&headers);
    let l = ui.l;
    let q = p.q.unwrap_or_default();
    let st = state.clone();
    let body = tokio::task::spawn_blocking(move || render_list(&st, l, &q)).await.unwrap_or_else(|e| task_error(l, e));
    shell(&ui, l.t("admin.nav.sites"), "/sites", &body, None)
}

fn render_list(state: &AdminState, l: L, q: &str) -> String {
    // Without a filter, the list from the latest snapshot (stats_cache).
    let cached = state.stats.get().filter(|_| q.trim().is_empty()).map(|s| s.sites.clone());
    let rows = cached.unwrap_or_else(|| {
        data::open_ro(&state.crawl_db()).ok().flatten().and_then(|c| data::sites(&c, q.trim(), 300).ok()).unwrap_or_default()
    });
    let stats = state.engine().and_then(|e| e.site_stats().ok()).unwrap_or_default();
    let boosts = Boosts::load(&state.ctx.data).unwrap_or_default();
    let t = |k: &str| l.t(&format!("admin.sites.{k}"));
    let mut rows_html = String::new();
    for r in &rows {
        let s = stats.get(&r.host).copied().unwrap_or_default();
        rows_html.push_str(&format!(
            r#"<tr><td><a href="/site?h={}">{}</a></td><td>{}</td><td class="n">{}</td><td class="n">{}</td><td class="n">{}</td><td class="n">{}</td><td>{}</td><td>{}</td><td><a class="btn small" href="/weights?site={}">{}</a></td></tr>"#,
            enc(&r.host),
            esc(&r.host),
            esc(&ui::lang_name(l, &r.lang)),
            int(r.pages as u64, l),
            if r.offline > 0 { int(r.offline as u64, l) } else { "—".into() },
            int(s.docs, l),
            dec(s.avg_pagerank as f64, 2, l),
            weight_cell(l, boosts.weight_for(&r.host)),
            if r.last_fetch > 0 { time(r.last_fetch, l) } else { "—".into() },
            enc(r.host.trim_start_matches("www.")),
            t("weight_btn"),
        ));
    }
    format!(
        r#"<h1>{}</h1>
<form class="inline" method="get" action="/sites"><input type="search" name="q" value="{}" placeholder="{}" aria-label="{}"><button class="btn" type="submit">{}</button></form>
<p class="sub">{}</p>
<div class="scroll"><table class="grid"><thead><tr><th>{}</th><th>{}</th><th class="n">{}</th><th class="n" title="{}">{}</th><th class="n">{}</th><th class="n">{}</th><th>{}</th><th>{}</th><th></th></tr></thead>
<tbody>{rows_html}</tbody></table></div>"#,
        l.t("admin.nav.sites"),
        esc(q),
        t("filter_placeholder"),
        t("filter_aria"),
        t("filter"),
        l.f("admin.sites.sub", &[("n", &rows.len())]),
        t("th_site"),
        t("th_lang"),
        t("th_archived"),
        t("th_offline_title"),
        t("th_offline"),
        t("th_indexed"),
        t("th_pagerank"),
        t("th_weight"),
        t("th_last"),
    )
}

/// "Similar sites" panel of the site's page.
fn similar(state: &AdminState, l: L, host: &str) -> String {
    let list = state.engine().map(|e| e.similar_sites(host, 10)).unwrap_or_default();
    let items: String = if list.is_empty() {
        format!(r#"<p class="sub">{}</p>"#, l.t("admin.sites.similar_none"))
    } else {
        let li: String = list
            .iter()
            .map(|(h, s)| format!(r#"<li><a href="/site?h={}">{}</a> <span class="muted small">{}%</span></li>"#, enc(h), esc(h), (s.clamp(0.0, 1.0) * 100.0).round()))
            .collect();
        format!("<ul class=\"similar\">{li}</ul>")
    };
    format!(r#"<section class="card wide"><h2>{}</h2>{items}</section>"#, l.t("admin.sites.similar_title"))
}

#[derive(Deserialize)]
pub struct DetailParams {
    h: String,
    ok: Option<String>,
    err: Option<String>,
}

pub async fn detail(State(state): State<Arc<AdminState>>, headers: HeaderMap, Query(p): Query<DetailParams>) -> Html<String> {
    let ui = Ui::from(&headers);
    let l = ui.l;
    let st = state.clone();
    let host = p.h.clone();
    let note = super::layout::flash(l, p.ok.as_deref(), p.err.as_deref());
    let body = note + &tokio::task::spawn_blocking(move || render_detail(&st, l, &host)).await.unwrap_or_else(|e| task_error(l, e));
    shell(&ui, &p.h, "/sites", &body, None)
}

fn render_detail(state: &AdminState, l: L, host: &str) -> String {
    let t = |k: &str| l.t(&format!("admin.sites.{k}"));
    let Some(c) = data::open_ro(&state.crawl_db()).ok().flatten() else {
        return format!("<h1>{}</h1>", t("not_found"));
    };
    let pages = data::site_pages(&c, host, 500).unwrap_or_default();
    let (queued, skipped, dup) = data::site_status(&c, host).unwrap_or_default();
    let s = state.engine().and_then(|e| e.site_stats().ok()).and_then(|m| m.get(host).copied()).unwrap_or_default();
    let w = Boosts::load(&state.ctx.data).unwrap_or_default().weight_for(host);
    let public = state.public_url();
    let mut rows = String::new();
    for p in &pages {
        let date = if p.published > 0 { time(p.published, l) } else { "—".into() };
        rows.push_str(&format!(
            r#"<tr><td><a href="{}" rel="noopener">{}</a><div class="muted small">{}</div></td><td>{}</td><td>{}</td><td>{}</td><td><a href="{}/cache?id={}">{}</a></td></tr>"#,
            esc(&p.url),
            esc(if p.title.is_empty() { &p.url } else { &p.title }),
            esc(&p.url),
            esc(&p.lang),
            date,
            time(p.fetched_at, l),
            esc(&public),
            p.id,
            t("cache"),
        ));
    }
    let fig = |v: String, k: &str| format!("<div><b>{v}</b><span>{}</span></div>", t(k));
    let figs = [
        fig(int(pages.len() as u64, l), "fig_archived"),
        fig(int(s.docs, l), "fig_indexed"),
        fig(dec(s.avg_pagerank as f64, 2, l), "fig_pagerank"),
        fig(int(queued as u64, l), "fig_queued"),
        fig(int((skipped + dup) as u64, l), "fig_skipped"),
        fig(weight_cell(l, w), "fig_weight"),
    ]
    .concat();
    format!(
        r#"<p><a href="/sites">{}</a></p><h1>{}</h1>
<div class="figs">{figs}</div>
<p class="acts"><a class="btn" href="/weights?site={}">{}</a> {}</p>
{}
<div class="scroll"><table class="grid"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th></th></tr></thead><tbody>{rows}</tbody></table></div>"#,
        t("all_sites"),
        esc(host),
        enc(host.trim_start_matches("www.")),
        t("change_weight"),
        super::refetch::button(state, l, host),
        similar(state, l, host),
        t("th_page"),
        t("th_lang"),
        t("th_published"),
        t("th_fetched"),
    )
}
