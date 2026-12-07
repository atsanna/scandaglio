// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Evaluation page: runs of the test set with their averages, query-by-query
//! comparison between two runs, editing of the test queries and starting a
//! new run.
//!
//! The evaluation runs as a job in the background lane (`scandaglio
//! valuta`): it reads the index without writing it, so it need not wait for
//! or block crawl, import and index in the main lane, which last hours and
//! hold the archive; the background lane hosts the vectors (a few minutes
//! after the first computation) and the maps, and is almost always free.

mod editor;
mod history;

use super::jobs::{Lane, Then};
use super::layout::{check_post, flash, shell, token_field};
use super::ui::{redirect, Ui};
use super::AdminState;
use crate::eval::judgments;
use crate::i18n::L;
use crate::web::esc;
use axum::extract::{Form, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, Response};
use serde::Deserialize;
use std::sync::Arc;

pub use editor::{delete, save};

pub const PATH: &str = "/evaluation";

#[derive(Deserialize, Default)]
pub struct PageParams {
    ok: Option<String>,
    err: Option<String>,
    /// Runs to compare: "file.json:configuration index".
    a: Option<String>,
    b: Option<String>,
    /// Query to edit (language:text).
    q: Option<String>,
    /// Text for a new query (from the votes on the AI overview).
    nuova: Option<String>,
}

/// Panel to start an evaluation, with the configurations it will compare.
fn start_card(state: &AdminState, l: L, queries: &[judgments::Query]) -> String {
    let t = |k: &str| l.t(&format!("admin.assess.{k}"));
    let cfg = crate::config::current();
    let judged = queries.iter().filter(|q| !q.expected.is_empty()).count();
    let mut variants = String::new();
    for v in &cfg.eval.variants {
        variants.push_str(&format!("<li><code>{}</code></li>", esc(v)));
    }
    let lane = state.jobs.lock().unwrap().label(Lane::Background);
    let action = match lane {
        Some("eval") => format!(r#"<p><span class="st st-in-corso">{}</span> <a href="/jobs">{}</a></p>"#, t("running"), t("running_link")),
        Some(other) => format!(
            r#"<button class="btn primary" type="submit" disabled>{}</button> <span class="muted small">{}</span>"#,
            t("start"),
            esc(&l.f("admin.assess.busy", &[("job", &l.t(&format!("admin.job.{other}")))]))
        ),
        None => format!(r#"<button class="btn primary" type="submit">{}</button>"#, t("start")),
    };
    format!(
        r#"<section class="card wide"><h2>{}</h2><p class="sub">{}</p>
<p>{}</p><ul class="small">{variants}</ul><p class="muted small">{}</p>
<form method="post" action="{PATH}/avvia">{}{action}</form></section>"#,
        t("start_title"),
        esc(&l.f(
            "admin.assess.start_sub",
            &[("n", &queries.len()), ("judged", &judged), ("path", &judgments::path(&state.ctx.data).display())]
        )),
        t("variants_label"),
        t("variants_hint"),
        token_field(state),
    )
}

pub async fn page(State(state): State<Arc<AdminState>>, headers: HeaderMap, Query(p): Query<PageParams>) -> Html<String> {
    let ui = Ui::from(&headers);
    let l = ui.l;
    let title = l.t("admin.assess.title");
    let mut h = format!(r#"<h1>{title}</h1>{}<p class="lead">{}</p>"#, flash(l, p.ok.as_deref(), p.err.as_deref()), l.t("admin.assess.lead"));
    let queries = match judgments::load(&state.ctx.data) {
        Ok(q) => q,
        Err(e) => {
            h.push_str(&format!(r#"<p class="flash err">{}</p>"#, esc(&format!("{e:#}"))));
            Vec::new()
        }
    };
    h.push_str(&start_card(&state, l, &queries));
    h.push_str(&history::cards(&state.ctx.data, l, p.a.as_deref(), p.b.as_deref()));
    h.push_str(&crate::admin::ai_votes::card(&state.ctx.data, l));
    h.push_str(&editor::cards(&state, l, &queries, p.q.as_deref(), p.nuova.as_deref()));
    let running = state.jobs.lock().unwrap().label(Lane::Background) == Some("eval");
    shell(&ui, title, PATH, &h, running.then_some(10))
}

#[derive(Deserialize)]
pub struct StartForm {
    t: String,
}

pub async fn start(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<StartForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let mut jobs = state.jobs.lock().unwrap();
    jobs.poll(&state.ctx);
    if jobs.busy(Lane::Background) {
        return redirect(PATH, "err", "job_busy");
    }
    match jobs.spawn(&state.ctx, Lane::Background, "eval", &["evaluate".into()], Then::Nothing) {
        Ok(()) => redirect(PATH, "ok", "assess_started"),
        Err(e) => redirect(PATH, "err", &e.to_string()),
    }
}
