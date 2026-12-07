// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Pagina Scorciatoie: l'elenco dei «!bang» (`!w roma` → Wikipedia), con
//! aggiunta, modifica e cancellazione. Il server pubblico le ricarica da solo.

use super::layout::{check_post, flash, shell, token_field};
use super::ui::{msg, redirect, Ui};
use super::AdminState;
use crate::web::esc;
use axum::extract::{Form, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, Response};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize, Default)]
pub struct PageParams {
    ok: Option<String>,
    err: Option<String>,
}

pub async fn page(State(state): State<Arc<AdminState>>, headers: HeaderMap, Query(p): Query<PageParams>) -> Html<String> {
    let ui = Ui::from(&headers);
    let l = ui.l;
    let t = |k: &str| l.t(&format!("admin.bangs.{k}"));
    let list = crate::bangs::list(&state.ctx.data).unwrap_or_default();
    let mut rows = String::new();
    for b in &list {
        rows.push_str(&format!(
            r#"<tr><td><code>!{}</code></td><td>{}</td><td class="muted small">{}</td><td class="act"><form method="post" action="/scorciatoie/elimina">{}<input type="hidden" name="key" value="{}"><button class="btn small danger" type="submit">{}</button></form></td></tr>"#,
            esc(&b.key),
            esc(&b.name),
            esc(&b.url),
            token_field(&state),
            esc(&b.key),
            t("delete")
        ));
    }
    let body = format!(
        r#"<h1>{title}</h1>{flash}<p class="lead">{lead}</p>
<section class="card wide"><h2>{add}</h2><form class="stack-form" method="post" action="/scorciatoie">{tok}
<label for="key">{key}</label><input id="key" name="key" required maxlength="20" placeholder="w">
<label for="name">{name}</label><input id="name" name="name" placeholder="Wikipedia">
<label for="url">{url}</label><input id="url" name="url" required placeholder="https://{{lang}}.wikipedia.org/w/index.php?search={{q}}">
<button class="btn primary" type="submit">{save}</button></form><p class="sub">{hint}</p></section>
<section class="card wide"><div class="scroll"><table class="grid"><thead><tr><th>{th_key}</th><th>{th_name}</th><th>{th_url}</th><th></th></tr></thead><tbody>{rows}</tbody></table></div></section>"#,
        title = t("title"),
        flash = flash(l, p.ok.as_deref(), p.err.as_deref()),
        lead = t("lead"),
        add = t("add"),
        tok = token_field(&state),
        key = t("key"),
        name = t("name"),
        url = t("url"),
        save = t("save"),
        hint = t("hint"),
        th_key = t("th_key"),
        th_name = t("th_name"),
        th_url = t("th_url"),
    );
    shell(&ui, t("title"), "/scorciatoie", &body, None)
}

#[derive(Deserialize)]
pub struct SaveForm {
    t: String,
    key: String,
    name: Option<String>,
    url: String,
}

pub async fn save(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<SaveForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    match crate::bangs::set(&state.ctx.data, &f.key, f.name.as_deref().unwrap_or(""), &f.url) {
        Ok(()) => redirect("/scorciatoie", "ok", &msg("bang_saved", &[("key", f.key.trim().trim_start_matches('!'))])),
        Err(e) => redirect("/scorciatoie", "err", &e.to_string()),
    }
}

#[derive(Deserialize)]
pub struct DeleteForm {
    t: String,
    key: String,
}

pub async fn delete(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<DeleteForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    match crate::bangs::delete(&state.ctx.data, &f.key) {
        Ok(()) => redirect("/scorciatoie", "ok", "done"),
        Err(e) => redirect("/scorciatoie", "err", &e.to_string()),
    }
}
