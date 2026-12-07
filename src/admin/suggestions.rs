// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Segnalazioni: siti da indicizzare proposti dal pubblico o aggiunti qui.
//! Le approvate vengono visitate per prime al prossimo crawl, poi passano a
//! «indicizzata».

use super::format::time;
use super::layout::{check_post, flash, shell, token_field};
use super::ui::{self, redirect, Ui};
use super::AdminState;
use crate::i18n::L;
use crate::settings::{self, Settings};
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

fn action(state: &AdminState, url: &str, status: &str, label: &str, class: &str) -> String {
    format!(
        r#"<form method="post" action="/segnalazioni/stato">{}<input type="hidden" name="url" value="{}"><input type="hidden" name="status" value="{status}"><button class="btn small {class}" type="submit">{label}</button></form>"#,
        token_field(state),
        esc(url)
    )
}

/// Tabella delle segnalazioni, con le azioni possibili per ciascuna.
/// Perché una segnalazione approvata non è ancora indicizzata, dall'archivio del crawler.
fn why(conn: Option<&rusqlite::Connection>, l: L, s: &settings::Suggestion) -> String {
    if s.status != settings::APPROVED {
        return String::new();
    }
    let state = conn.and_then(|c| super::data::crawl_state(c, &s.url));
    let text = match state {
        None => l.t("admin.why.not_seen").to_string(),
        Some((status, reason)) => match reason.as_deref() {
            Some(r) => {
                let (code, detail) = r.split_once(':').unwrap_or((r, ""));
                let key = if code == "network" { format!("admin.why.network_{detail}") } else { format!("admin.why.{code}") };
                let text = l.try_t(&key).map(|t| t.replace("{code}", detail)).unwrap_or_else(|| r.to_string());
                if status == crate::store::ST_QUEUED { l.f("admin.why.queued_after", &[("why", &text)]) } else { text }
            }
            None if status == crate::store::ST_QUEUED => l.t("admin.why.queued").to_string(),
            None if status == crate::store::ST_STORED => l.t("admin.why.stored").to_string(),
            None => l.t("admin.why.unknown").to_string(),
        },
    };
    format!(r#"<div class="why small">{}</div>"#, esc(&text))
}

fn table(state: &AdminState, l: L, list: &[settings::Suggestion]) -> String {
    let t = |k: &str| l.t(&format!("admin.sugg.{k}"));
    let conn = super::data::open_ro(&state.crawl_db()).ok().flatten();
    if list.is_empty() {
        return format!(r#"<p class="sub">{}</p>"#, t("none"));
    }
    let mut rows = String::new();
    for s in list {
        let mut acts = String::new();
        if s.status != settings::APPROVED && s.status != settings::INDEXED {
            acts.push_str(&action(state, &s.url, settings::APPROVED, t("approve"), "primary"));
        }
        if s.status == settings::PENDING || s.status == settings::APPROVED {
            acts.push_str(&action(state, &s.url, settings::REJECTED, t("reject"), ""));
        }
        acts.push_str(&action(state, &s.url, "elimina", t("delete"), "danger"));
        rows.push_str(&format!(
            r#"<tr><td><a href="{}" rel="noopener noreferrer">{}</a>{}{}</td><td>{}</td><td><span class="st st-{}">{}</span></td><td>{}</td><td class="act">{acts}</td></tr>"#,
            esc(&s.url),
            esc(&s.url),
            if s.note.is_empty() { String::new() } else { format!(r#"<div class="muted small">{}</div>"#, esc(&s.note)) },
            why(conn.as_ref(), l, s),
            esc(&ui::stored(l, "source", &s.source)),
            esc(&s.status.replace('_', "-")),
            esc(&ui::stored(l, "sugg", &s.status)),
            time(s.added, l),
        ));
    }
    format!(
        r#"<div class="scroll"><table class="grid"><thead><tr><th>{}</th><th>{}</th><th>{}</th><th>{}</th><th></th></tr></thead><tbody>{rows}</tbody></table></div>"#,
        t("th_url"),
        t("th_source"),
        t("th_status"),
        t("th_added")
    )
}

pub async fn page(State(state): State<Arc<AdminState>>, headers: HeaderMap, Query(p): Query<PageParams>) -> Html<String> {
    let ui = Ui::from(&headers);
    let l = ui.l;
    let t = |k: &str| l.t(&format!("admin.sugg.{k}"));
    let list = Settings::open(&state.ctx.data).and_then(|s| s.suggestions()).unwrap_or_default();
    let pending = list.iter().filter(|s| s.status == settings::PENDING).count();
    let title = l.t("admin.nav.suggestions");
    let body = format!(
        r#"<h1>{title}{}</h1>{}
<p class="lead">{}</p>
<div class="cards"><section class="card"><h2>{}</h2><form class="stack-form" method="post" action="/segnalazioni">{}
<label for="url">{}</label><input id="url" name="url" type="url" placeholder="{}" required>
<label for="note">{}</label><input id="note" name="note" type="text" maxlength="200">
<button class="btn primary" type="submit">{}</button></form></section>
<section class="card wide"><h2>{}</h2>{}</section></div>"#,
        if pending > 0 { format!(" <small class=\"badge\">{}</small>", l.n("admin.sugg.badge", pending as u64)) } else { String::new() },
        flash(l, p.ok.as_deref(), p.err.as_deref()),
        t("lead"),
        t("add"),
        token_field(&state),
        t("url_label"),
        t("url_placeholder"),
        t("note_label"),
        t("add_approve"),
        t("list"),
        table(&state, l, &list),
    );
    shell(&ui, title, "/segnalazioni", &body, None)
}

#[derive(Deserialize)]
pub struct AddForm {
    t: String,
    url: String,
    note: Option<String>,
}

pub async fn add(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<AddForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let Some(u) = crate::urlnorm::parse_abs(&f.url) else {
        return redirect("/segnalazioni", "err", "sugg_invalid_url");
    };
    let note = f.note.unwrap_or_default();
    match Settings::open(&state.ctx.data).and_then(|s| s.add_suggestion(u.as_str(), note.trim(), "amministrazione", settings::APPROVED)) {
        Ok(true) => {
            let outcome = state.jobs.lock().unwrap().suggestion_approved(&state.ctx);
            let key = match outcome {
                super::jobs::SuggestOutcome::Manual => "sugg_added",
                o => super::jobs::approved_message(o),
            };
            redirect("/segnalazioni", "ok", key)
        }
        Ok(false) => redirect("/segnalazioni", "err", "sugg_exists"),
        Err(e) => redirect("/segnalazioni", "err", &e.to_string()),
    }
}

#[derive(Deserialize)]
pub struct StatusForm {
    t: String,
    url: String,
    status: String,
}

pub async fn set_status(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<StatusForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let res = Settings::open(&state.ctx.data).and_then(|s| match f.status.as_str() {
        "elimina" => s.delete_suggestion(&f.url).map(|_| true),
        st @ (settings::APPROVED | settings::REJECTED) => s.set_suggestion_status(&f.url, st).map(|_| true),
        _ => Ok(false),
    });
    match res {
        Ok(true) if f.status == settings::APPROVED => {
            let outcome = state.jobs.lock().unwrap().suggestion_approved(&state.ctx);
            redirect("/segnalazioni", "ok", super::jobs::approved_message(outcome))
        }
        Ok(true) => redirect("/segnalazioni", "ok", "done"),
        Ok(false) => redirect("/segnalazioni", "err", "sugg_bad_status"),
        Err(e) => redirect("/segnalazioni", "err", &e.to_string()),
    }
}
