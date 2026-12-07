// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Site weights: promote among the top results, demote, exclude.
//! The public server applies the changes within a few seconds, without a restart.

use super::format::{factor, time};
use super::layout::{check_post, flash, shell, task_error, token_field};
use super::ui::{msg, redirect, Ui};
use super::AdminState;
use crate::i18n::L;
use crate::search::{Results, SearchOptions};
use crate::settings::{normalize_site, Settings};
use crate::web::esc;
use axum::extract::{Form, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, Response};
use serde::Deserialize;
use std::collections::HashMap;
use std::sync::Arc;

#[derive(Deserialize, Default)]
pub struct PageParams {
    site: Option<String>,
    q: Option<String>,
    ok: Option<String>,
    err: Option<String>,
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

/// Weight with a decimal point, for the form's number field.
fn plain(w: f64) -> String {
    let s = format!("{w:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

pub async fn page(State(state): State<Arc<AdminState>>, headers: HeaderMap, Query(p): Query<PageParams>) -> Html<String> {
    let ui = Ui::from(&headers);
    let l = ui.l;
    let st = state.clone();
    let body = tokio::task::spawn_blocking(move || render(&st, l, &p)).await.unwrap_or_else(|e| task_error(l, e));
    shell(&ui, l.t("admin.nav.boosts"), "/weights", &body, None)
}

/// Table of active weights.
fn active_table(state: &AdminState, l: L, boosts: &[crate::settings::Boost]) -> String {
    let t = |k: &str| l.t(&format!("admin.boosts.{k}"));
    if boosts.is_empty() {
        return format!(r#"<p class="sub">{}</p>"#, t("none"));
    }
    let mut rows = String::new();
    for b in boosts {
        let kind = if b.weight <= 0.0 {
            format!(r#"<span class="st st-esclusa">{}</span>"#, l.t("admin.common.excluded"))
        } else if b.weight >= 1.0 {
            format!(r#"<span class="st st-promosso">× {}</span>"#, factor(b.weight, l))
        } else {
            format!(r#"<span class="st st-retrocesso">× {}</span>"#, factor(b.weight, l))
        };
        rows.push_str(&format!(
            r#"<tr><td><a href="/site?h={}">{}</a></td><td>{kind}</td><td>{}</td><td>{}</td><td class="act"><a class="btn small" href="/weights?site={}">{}</a><form method="post" action="/weights/delete">{}<input type="hidden" name="site" value="{}"><button class="btn small danger" type="submit">{}</button></form></td></tr>"#,
            enc(&b.site),
            esc(&b.site),
            esc(&b.note),
            time(b.updated, l),
            enc(&b.site),
            t("edit"),
            token_field(state),
            esc(&b.site),
            t("remove"),
        ));
    }
    format!(
        r#"<div class="scroll"><table class="grid"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th></th></tr></thead><tbody>{rows}</tbody></table></div>"#,
        t("th_site"),
        t("th_weight"),
        t("th_note"),
        t("th_updated")
    )
}

fn render(state: &AdminState, l: L, p: &PageParams) -> String {
    let boosts = Settings::open(&state.ctx.data).and_then(|s| s.boosts()).unwrap_or_default();
    let site = p.site.clone().unwrap_or_default();
    let current = boosts.iter().find(|b| b.site == site);
    let (w, note) = current.map(|b| (plain(b.weight), b.note.clone())).unwrap_or(("2".into(), String::new()));
    let t = |k: &str| l.t(&format!("admin.boosts.{k}"));
    format!(
        r#"<h1>{}</h1>{}
<p class="lead">{}</p>
<div class="cards"><section class="card"><h2>{}</h2>
<form class="stack-form" method="post" action="/weights">{}
<label for="site">{}</label><input id="site" name="site" type="text" value="{}" placeholder="{}" required>
<label for="weight">{}</label><div class="weight"><input id="weight" name="weight" type="number" min="0" max="10" step="0.1" value="{w}" required>
<span class="presets"><button type="button" data-w="0">{}</button><button type="button" data-w="0.5">× {}</button><button type="button" data-w="2">× 2</button><button type="button" data-w="5">× 5</button></span></div>
<label for="note">{}</label><input id="note" name="note" type="text" value="{}" maxlength="200" placeholder="{}">
<button class="btn primary" type="submit">{}</button></form></section>
<section class="card"><h2>{}</h2>{}</section></div>
{}
<script>document.querySelectorAll('.presets button').forEach(b=>b.addEventListener('click',()=>{{document.getElementById('weight').value=b.dataset.w}}))</script>"#,
        l.t("admin.nav.boosts"),
        flash(l, p.ok.as_deref(), p.err.as_deref()),
        t("lead"),
        if current.is_some() { t("edit_title") } else { t("add_title") },
        token_field(state),
        t("site_label"),
        esc(&site),
        t("site_placeholder"),
        t("weight_label"),
        t("preset_exclude"),
        factor(0.5, l),
        t("note_label"),
        esc(&note),
        t("note_placeholder"),
        t("save"),
        t("active"),
        active_table(state, l, &boosts),
        preview(state, l, p.q.as_deref().unwrap_or("")),
    )
}

/// The same search without and with weights, with how far each result moved.
fn preview(state: &AdminState, l: L, q: &str) -> String {
    let t = |k: &str| l.t(&format!("admin.boosts.{k}"));
    let form = format!(
        r#"<section class="card wide"><h2>{}</h2><form class="inline" method="get" action="/weights"><input type="search" name="q" value="{}" placeholder="{}" aria-label="{}"><button class="btn" type="submit">{}</button></form>"#,
        t("preview"),
        esc(q),
        t("try_placeholder"),
        t("try_aria"),
        t("compare")
    );
    if q.trim().is_empty() {
        return form + "</section>";
    }
    let Some(e) = state.engine() else { return form + &format!("<p>{}</p></section>", t("no_index")) };
    let run = |use_boosts: bool| e.search(q, &SearchOptions { use_boosts, ..Default::default() }).ok();
    let (Some(plain), Some(weighted)) = (run(false), run(true)) else { return form + "</section>" };
    let before: HashMap<&str, usize> = plain.hits.iter().enumerate().map(|(i, h)| (h.url.as_str(), i)).collect();
    let list = |r: &Results, compare: bool| -> String {
        let mut s = String::from("<ol class=\"cmp\">");
        for (i, h) in r.hits.iter().enumerate() {
            let mv = if !compare {
                String::new()
            } else {
                match before.get(h.url.as_str()) {
                    Some(&j) if j > i => format!(r#"<span class="up">↑{}</span>"#, j - i),
                    Some(&j) if j < i => format!(r#"<span class="down">↓{}</span>"#, i - j),
                    Some(_) => String::new(),
                    None => format!(r#"<span class="up">{}</span>"#, t("new")),
                }
            };
            s.push_str(&format!(r#"<li>{mv}<b>{}</b><span>{}</span></li>"#, esc(&h.title), esc(&h.host)));
        }
        s + "</ol>"
    };
    format!(
        r#"{form}<div class="two"><div><h3>{}</h3>{}</div><div><h3>{}</h3>{}</div></div></section>"#,
        t("without"),
        list(&plain, false),
        t("with"),
        list(&weighted, true)
    )
}

#[derive(Deserialize)]
pub struct SaveForm {
    t: String,
    site: String,
    weight: String,
    note: Option<String>,
}

pub async fn save(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<SaveForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let Some(site) = normalize_site(&f.site) else {
        return redirect("/weights", "err", "boost_invalid_site");
    };
    let weight: f64 = match f.weight.replace(',', ".").trim().parse() {
        Ok(w) if (0.0..=10.0).contains(&w) => w,
        _ => return redirect("/weights", "err", "boost_range"),
    };
    let note = f.note.unwrap_or_default();
    let w = factor(weight, Ui::from(&headers).l);
    match Settings::open(&state.ctx.data).and_then(|s| s.set_boost(&site, weight, note.trim())) {
        Ok(()) => redirect("/weights", "ok", &msg("boost_saved", &[("site", &site), ("w", &w)])),
        Err(e) => redirect("/weights", "err", &e.to_string()),
    }
}

#[derive(Deserialize)]
pub struct DeleteForm {
    t: String,
    site: String,
}

pub async fn delete(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<DeleteForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    match Settings::open(&state.ctx.data).and_then(|s| s.delete_boost(&f.site)) {
        Ok(()) => redirect("/weights", "ok", &msg("boost_removed", &[("site", &f.site)])),
        Err(e) => redirect("/weights", "err", &e.to_string()),
    }
}
