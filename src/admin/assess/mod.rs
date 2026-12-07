// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Pagina Valutazione: esecuzioni dell'insieme di prova con le medie, confronto
//! ricerca per ricerca fra due esecuzioni, modifica delle ricerche di prova e
//! avvio di una nuova esecuzione.
//!
//! La valutazione gira come lavoro nella corsia in background (`scandaglio
//! valuta`): legge l'indice senza scriverlo, quindi non deve aspettare né
//! bloccare crawl, import e indice della corsia principale, che durano ore e
//! tengono l'archivio; la corsia in background ospita i vettori (dopo il primo
//! calcolo, pochi minuti) e le mappe, ed è libera quasi sempre.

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

pub const PATH: &str = "/valutazione";

#[derive(Deserialize, Default)]
pub struct PageParams {
    ok: Option<String>,
    err: Option<String>,
    /// Esecuzioni da confrontare: "file.json:indice della configurazione".
    a: Option<String>,
    b: Option<String>,
    /// Ricerca da modificare (lingua:testo).
    q: Option<String>,
    /// Testo per una ricerca nuova (dai voti alla panoramica AI).
    nuova: Option<String>,
}

/// Riquadro per avviare una valutazione, con le configurazioni che confronterà.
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
        Some("eval") => format!(r#"<p><span class="st st-in-corso">{}</span> <a href="/lavori">{}</a></p>"#, t("running"), t("running_link")),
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
    match jobs.spawn(&state.ctx, Lane::Background, "eval", &["valuta".into()], Then::Nothing) {
        Ok(()) => redirect(PATH, "ok", "assess_started"),
        Err(e) => redirect(PATH, "err", &e.to_string()),
    }
}
