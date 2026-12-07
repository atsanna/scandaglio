// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! "Backup" card on the Crawl and index page: the existing backups (date and
//! size), "Back up now" and, for each one, verification and restore with
//! confirmation. Backup and verification run in the background lane, restore
//! in the main lane (it writes the archive), followed by the index if the
//! backup did not contain it.

use crate::admin::format::{bytes, time};
use crate::admin::jobs::{Lane, Then};
use crate::admin::layout::{check_post, token_field};
use crate::admin::ui::redirect;
use crate::admin::AdminState;
use crate::i18n::L;
use crate::web::esc;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Redirect, Response};
use axum::Form;
use serde::Deserialize;
use std::path::PathBuf;
use std::sync::Arc;

fn base() -> PathBuf {
    crate::config::base_dir().map(|p| p.to_path_buf()).unwrap_or_else(|| PathBuf::from("."))
}

pub fn card(state: &AdminState, l: L, main_busy: bool, bg_busy: bool) -> String {
    let t = |k: &str| l.t(&format!("admin.backup.{k}"));
    let dir = crate::backup::dir(&base());
    let list = crate::backup::list(&dir);
    let cfg = crate::config::current();
    let mut rows = String::new();
    for (name, size, at) in &list {
        let full = name.contains("-completo");
        rows.push_str(&format!(
            r#"<tr><td>{}</td><td class="n">{}</td><td>{}</td><td class="actions">
<form method="post" action="/jobs/backup/verify">{}<input type="hidden" name="f" value="{n}"><button class="btn" type="submit"{dis_bg}>{}</button></form>
<form method="post" action="/jobs/backup/restore" onsubmit="return confirm('{}')">{}<input type="hidden" name="f" value="{n}"><button class="btn danger" type="submit"{dis_main}>{}</button></form></td></tr>"#,
            time(*at, l),
            bytes(*size, l),
            if full { t("kind_full") } else { t("kind_base") },
            token_field(state),
            t("verify"),
            esc(&t("confirm").replace('\'', "\\'")),
            token_field(state),
            t("restore"),
            n = esc(name),
            dis_bg = if bg_busy { " disabled" } else { "" },
            dis_main = if main_busy { " disabled" } else { "" },
        ));
    }
    let table = if rows.is_empty() {
        format!(r#"<p class="muted">{}</p>"#, t("none"))
    } else {
        format!(r#"<div class="scroll"><table class="grid"><thead><tr><th>{}</th><th class="n">{}</th><th>{}</th><th></th></tr></thead><tbody>{rows}</tbody></table></div>"#, t("col_when"), t("col_size"), t("col_kind"))
    };
    format!(
        r#"<section class="card wide" id="backup"><h2>{}</h2><p class="sub">{}</p>
<p class="muted small">{}</p>{table}
<form class="stack-form" method="post" action="/jobs/backup">{}
<label class="check"><input type="checkbox" name="completo" value="1"{}> {}</label>
<div><button class="btn primary" type="submit"{}>{}</button>{}</div></form>
<p class="muted small">{}</p></section>"#,
        t("title"),
        t("lead"),
        esc(&l.f("admin.backup.where", &[("dir", &dir.display().to_string()), ("keep", &cfg.backup.keep)])),
        token_field(state),
        if cfg.backup.full { " checked" } else { "" },
        t("full"),
        if bg_busy { " disabled" } else { "" },
        t("now"),
        if bg_busy { format!(r#" <span class="muted small">{}</span>"#, t("busy")) } else { String::new() },
        t("restore_note"),
    )
}

#[derive(Deserialize)]
pub struct NowForm {
    t: String,
    completo: Option<String>,
}

pub async fn now(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<NowForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let mut args = vec!["backup".to_string()];
    if f.completo.is_some() {
        args.push("--full".into());
    }
    let mut jobs = state.jobs.lock().unwrap();
    jobs.poll(&state.ctx);
    if jobs.busy(Lane::Background) {
        return redirect("/jobs", "err", "job_busy");
    }
    match jobs.spawn(&state.ctx, Lane::Background, "backup", &args, Then::Nothing) {
        Ok(()) => Redirect::to("/jobs").into_response(),
        Err(e) => redirect("/jobs", "err", &e.to_string()),
    }
}

#[derive(Deserialize)]
pub struct FileForm {
    t: String,
    f: String,
}

/// The chosen file, only if it is a backup in the folder (no paths elsewhere).
fn chosen(f: &str) -> Option<PathBuf> {
    let dir = crate::backup::dir(&base());
    crate::backup::list(&dir).into_iter().find(|(n, _, _)| n == f).map(|(n, _, _)| dir.join(n))
}

pub async fn verify(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<FileForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let Some(file) = chosen(&f.f) else { return redirect("/jobs", "err", "backup_missing") };
    let mut jobs = state.jobs.lock().unwrap();
    jobs.poll(&state.ctx);
    if jobs.busy(Lane::Background) {
        return redirect("/jobs", "err", "job_busy");
    }
    match jobs.spawn(&state.ctx, Lane::Background, "backup", &["restore".into(), file.display().to_string()], Then::Nothing) {
        Ok(()) => Redirect::to("/jobs").into_response(),
        Err(e) => redirect("/jobs", "err", &e.to_string()),
    }
}

pub async fn restore(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<FileForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let Some(file) = chosen(&f.f) else { return redirect("/jobs", "err", "backup_missing") };
    let full = f.f.contains("-completo");
    let mut jobs = state.jobs.lock().unwrap();
    jobs.poll(&state.ctx);
    if jobs.busy(Lane::Main) || jobs.busy(Lane::Background) {
        return redirect("/jobs", "err", "job_busy");
    }
    // Without an index in the backup, it is rebuilt after the restore (then the vectors).
    let (label, then) = if full { ("restore", Then::Nothing) } else { ("restore_index", Then::Index) };
    match jobs.spawn(&state.ctx, Lane::Main, label, &["restore".into(), file.display().to_string(), "--yes".into()], then) {
        Ok(()) => Redirect::to("/jobs").into_response(),
        Err(e) => redirect("/jobs", "err", &e.to_string()),
    }
}
