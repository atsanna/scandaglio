// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! «Segnala un sito»: chiunque può proporre un indirizzo da indicizzare.
//! La segnalazione resta in attesa finché l'amministrazione non la approva.

use super::layout::{footer, page, simple_header, title};
use super::prefs::Prefs;
use super::util::esc;
use super::state::AppState;
use crate::settings::{self, Settings};
use axum::extract::{Form, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde::Deserialize;
use std::sync::Arc;

/// Segnalazioni pubbliche accettate al massimo in un'ora, contro gli abusi.

#[derive(Deserialize, Default)]
pub(crate) struct ReportQuery {
    esito: Option<String>,
}

pub(crate) async fn report_page(headers: HeaderMap, Query(q): Query<ReportQuery>) -> Html<String> {
    let prefs = Prefs::from_headers(&headers);
    let l = prefs.l;
    let msg = match q.esito.as_deref() {
        Some("ok") => ("status", "report.ok"),
        Some("gia") => ("status", "report.already"),
        Some("troppe") => ("alert", "report.too_many"),
        Some("errore") => ("alert", "report.invalid"),
        _ => ("", ""),
    };
    let msg = if msg.1.is_empty() { String::new() } else { format!(r#"<p class="saved" role="{}">{}</p>"#, msg.0, l.t(msg.1)) };
    let body = format!(
        r#"{}<div class="wrap doc"><h1>{}</h1>{msg}
<p>{}</p>
<form class="form" method="post" action="/segnala">
<label for="url">{}</label><input type="text" id="url" name="url" placeholder="{}" required maxlength="400"><span class="hint">{}</span>
<label for="note">{}</label><input type="text" id="note" name="note" maxlength="200"><span class="hint">{}</span>
<input type="text" name="sito_web" value="" tabindex="-1" autocomplete="off" aria-hidden="true" style="position:absolute;left:-9999px">
<div class="actions"><button class="btn primary" type="submit">{}</button></div>
</form>
<p class="hint">{}</p></div>{}"#,
        simple_header(l),
        l.t("nav.report"),
        l.t("report.intro"),
        l.t("report.url"),
        esc(l.t("report.url_placeholder")),
        l.t("report.url_hint"),
        l.t("report.note"),
        l.t("report.note_hint"),
        l.t("report.send"),
        l.t("report.robots"),
        footer(l)
    );
    page(&title(l, "nav.report"), &prefs, &body, "")
}

#[derive(Deserialize)]
pub(crate) struct ReportForm {
    url: String,
    note: Option<String>,
    /// Campo trappola: le persone non lo vedono, i programmi automatici lo riempiono.
    sito_web: Option<String>,
}

pub(crate) async fn report_submit(State(app): State<Arc<AppState>>, Form(f): Form<ReportForm>) -> Response {
    if f.sito_web.as_deref().is_some_and(|s| !s.is_empty()) {
        return Redirect::to("/segnala?esito=ok").into_response();
    }
    let Some(u) = crate::urlnorm::parse_abs(&f.url) else {
        return Redirect::to("/segnala?esito=errore").into_response();
    };
    let note: String = f.note.unwrap_or_default().chars().take(200).collect();
    let data = app.data.clone();
    let res = tokio::task::spawn_blocking(move || -> anyhow::Result<&'static str> {
        let s = Settings::open(&data)?;
        if s.recent_public(3600)? >= crate::config::current().server.reports_per_hour {
            return Ok("troppe");
        }
        let added = s.add_suggestion(u.as_str(), note.trim(), "pubblico", settings::PENDING)?;
        Ok(if added { "ok" } else { "gia" })
    })
    .await;
    let esito = match res {
        Ok(Ok(e)) => e,
        _ => "troppe",
    };
    Redirect::to(&format!("/segnala?esito={esito}")).into_response()
}
