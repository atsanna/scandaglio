// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Pagina Profili: i profili di ordinamento (data/profili.toml) con aggiunta,
//! modifica e cancellazione, l'anteprima di una ricerca con e senza profilo e
//! la valutazione di un profilo sull'insieme di prova (`scandaglio valuta
//! --profilo`). Il server pubblico ricarica il file da solo.

mod form;
mod preview;

use super::jobs::{Lane, Then};
use super::layout::{check_post, flash, shell, task_error, token_field};
use super::ui::{msg, redirect, Ui};
use super::AdminState;
use crate::i18n::L;
use crate::profiles::{store, Profile};
use crate::web::esc;
use axum::extract::{Form, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, Response};
use serde::Deserialize;
use std::sync::Arc;

pub const PATH: &str = "/profili";

fn t(l: L, k: &str) -> &'static str {
    l.t(&format!("admin.profiles.{k}"))
}

#[derive(Deserialize, Default)]
pub struct PageParams {
    /// Profilo da modificare.
    edit: Option<String>,
    /// Anteprima: ricerca e profilo.
    q: Option<String>,
    pr: Option<String>,
    ok: Option<String>,
    err: Option<String>,
}

pub async fn page(State(state): State<Arc<AdminState>>, headers: HeaderMap, Query(p): Query<PageParams>) -> Html<String> {
    let ui = Ui::from(&headers);
    let l = ui.l;
    let st = state.clone();
    let body = tokio::task::spawn_blocking(move || render(&st, l, &p)).await.unwrap_or_else(|e| task_error(l, e));
    shell(&ui, t(l, "title"), PATH, &body, None)
}

/// Le regole di un profilo in breve, per l'elenco.
fn summary(l: L, p: &Profile) -> String {
    let f = |k: &str, args: &[(&str, &dyn std::fmt::Display)]| l.f(&format!("admin.profiles.{k}"), args);
    let mut parts: Vec<String> = Vec::new();
    let n = |v: &[String]| v.len();
    if !p.sites.is_empty() {
        parts.push(f("s_sites", &[("n", &n(&p.sites))]));
    }
    if !p.exclude_sites.is_empty() {
        parts.push(f("s_exclude_sites", &[("n", &n(&p.exclude_sites))]));
    }
    if !p.langs.is_empty() {
        parts.push(f("s_langs", &[("v", &p.langs.join(", "))]));
    }
    if !p.filetypes.is_empty() {
        parts.push(f("s_filetypes", &[("v", &p.filetypes.join(", "))]));
    }
    if !p.kinds.is_empty() {
        parts.push(f("s_kinds", &[("v", &p.kinds.join(", "))]));
    }
    if !p.exclude_kinds.is_empty() {
        parts.push(f("s_exclude_kinds", &[("v", &p.exclude_kinds.join(", "))]));
    }
    if p.max_age_days > 0 {
        parts.push(f("s_age", &[("n", &p.max_age_days)]));
    }
    if !p.paths.is_empty() {
        parts.push(f("s_paths", &[("n", &n(&p.paths))]));
    }
    if !p.exclude_paths.is_empty() {
        parts.push(f("s_exclude_paths", &[("n", &n(&p.exclude_paths))]));
    }
    let weighted: usize = p.boosts.iter().map(|b| b.sites.len()).sum();
    if weighted > 0 {
        parts.push(f("s_boosts", &[("n", &weighted)]));
    }
    if !p.weights.is_empty() {
        parts.push(f("s_weights", &[("v", &p.weights)]));
    }
    if parts.is_empty() {
        parts.push(t(l, "s_nothing").to_string());
    }
    esc(&parts.join(" · "))
}

fn list_card(state: &AdminState, l: L, list: &[Profile]) -> String {
    if list.is_empty() {
        return format!(r#"<section class="card wide"><p class="sub">{}</p></section>"#, t(l, "none"));
    }
    let default = crate::config::current().profiles.default.trim().to_string();
    let mut rows = String::new();
    for p in list {
        let badge = if p.key == default { format!(r#" <span class="st st-promosso">{}</span>"#, t(l, "default_badge")) } else { String::new() };
        let key = url::form_urlencoded::byte_serialize(p.key.as_bytes()).collect::<String>();
        rows.push_str(&format!(
            r#"<tr><td><code>{}</code></td><td><b>{}</b>{badge}<br><span class="muted small">{}</span></td><td class="small">{}</td><td class="act"><a class="btn small" href="{PATH}?edit={key}#modifica">{}</a> <a class="btn small" href="{PATH}?pr={key}#anteprima">{}</a> <form method="post" action="{PATH}/elimina" onsubmit="return confirm(this.dataset.c)" data-c="{}">{}<input type="hidden" name="key" value="{}"><button class="btn small danger" type="submit">{}</button></form></td></tr>"#,
            esc(&p.key),
            esc(&p.name),
            esc(&p.description),
            summary(l, p),
            t(l, "edit"),
            t(l, "preview"),
            esc(t(l, "delete_confirm")),
            token_field(state),
            esc(&p.key),
            t(l, "delete"),
        ));
    }
    format!(
        r#"<section class="card wide"><div class="scroll"><table class="grid"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th></th></tr></thead><tbody>{rows}</tbody></table></div><p><a class="btn" href="{PATH}#modifica">{}</a></p></section>"#,
        t(l, "th_key"),
        t(l, "th_name"),
        t(l, "th_rules"),
        t(l, "new"),
    )
}

fn render(state: &AdminState, l: L, p: &PageParams) -> String {
    let (list, load_err) = match store::load(&state.ctx.data) {
        Ok(v) => (v, None),
        Err(e) => (Vec::new(), Some(format!("{e:#}"))),
    };
    let editing = p.edit.as_deref().and_then(|k| list.iter().find(|x| x.key == k));
    let err = p.err.clone().or(load_err);
    format!(
        r#"<h1>{}</h1>{}<p class="lead">{}</p>{}{}{}"#,
        t(l, "title"),
        flash(l, p.ok.as_deref(), err.as_deref()),
        t(l, "lead"),
        list_card(state, l, &list),
        preview::card(state, l, &list, p.pr.as_deref(), p.q.as_deref().unwrap_or("")),
        form::card(state, l, editing),
    )
}

pub async fn save(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(pairs): Form<Vec<(String, String)>>) -> Response {
    let token = pairs.iter().find(|(k, _)| k == "t").map(|(_, v)| v.as_str()).unwrap_or("");
    if let Err(r) = check_post(&state, &headers, token) {
        return r;
    }
    let old = pairs.iter().find(|(k, _)| k == "old_key").map(|(_, v)| v.clone());
    let result = form::from_form(&pairs).and_then(|p| {
        let key = p.key.trim().to_lowercase();
        store::upsert(&state.ctx.data, p, old.as_deref()).map(|_| key)
    });
    match result {
        Ok(key) => redirect(PATH, "ok", &msg("profile_saved", &[("key", &key)])),
        Err(e) => redirect(PATH, "err", &format!("{e:#}")),
    }
}

#[derive(Deserialize)]
pub struct KeyForm {
    t: String,
    key: String,
}

pub async fn delete(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<KeyForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    match store::delete(&state.ctx.data, &f.key) {
        Ok(()) => redirect(PATH, "ok", "profile_deleted"),
        Err(e) => redirect(PATH, "err", &format!("{e:#}")),
    }
}

/// Valutazione del profilo: `scandaglio valuta --profilo chiave` nella corsia in background.
pub async fn evaluate(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<KeyForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    if !crate::profiles::rules::valid_key(&f.key) {
        return redirect(PATH, "err", "job_unknown");
    }
    let mut jobs = state.jobs.lock().unwrap();
    jobs.poll(&state.ctx);
    if jobs.busy(Lane::Background) {
        return redirect(PATH, "err", "job_busy");
    }
    match jobs.spawn(&state.ctx, Lane::Background, "eval", &["valuta".into(), "--profilo".into(), f.key.clone()], Then::Nothing) {
        Ok(()) => redirect(PATH, "ok", "profile_eval_started"),
        Err(e) => redirect(PATH, "err", &e.to_string()),
    }
}
