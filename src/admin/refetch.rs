// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! «Riscarica il sito»: toglie dall'archivio le pagine e la coda di un sito e
//! lo rimette fra le segnalazioni approvate, così un crawl lo riscarica da capo
//! (le pagine più recenti per prime) e l'indice si aggiorna da solo.

use super::layout::check_post;
use super::ui::{msg, redirect};
use super::AdminState;
use crate::i18n::L;
use crate::settings::{self, Settings};
use crate::web::esc;
use axum::extract::{Form, State};
use axum::http::HeaderMap;
use axum::response::Response;
use serde::Deserialize;
use std::sync::Arc;

/// Pulsante della scheda del sito.
pub fn button(state: &AdminState, l: L, host: &str) -> String {
    format!(
        r#"<form method="post" action="/sito/riscarica" class="inline" onsubmit="return confirm(this.dataset.ask)" data-ask="{}">{}<input type="hidden" name="h" value="{}"><button class="btn" type="submit" title="{}">{}</button></form>"#,
        esc(l.t("admin.sites.refetch_confirm")),
        super::layout::token_field(state),
        esc(host),
        esc(l.t("admin.sites.refetch_help")),
        l.t("admin.sites.refetch")
    )
}

#[derive(Deserialize)]
pub struct RefetchForm {
    t: String,
    h: String,
}

pub async fn refetch(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<RefetchForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let back = format!("/sito?h={}", url::form_urlencoded::byte_serialize(f.h.as_bytes()).collect::<String>());
    if crate::lock::Lock::holder(&state.ctx.data, crate::lock::WRITER).is_some() {
        return redirect(&back, "err", "busy_writer");
    }
    let st = state.clone();
    let host = f.h.clone();
    let res = tokio::task::spawn_blocking(move || -> anyhow::Result<usize> {
        let n = crate::cleanup::forget_host(&st.crawl_db(), &host)?;
        let url = format!("https://{host}/");
        let s = Settings::open(&st.ctx.data)?;
        if !s.add_suggestion(&url, "", "amministrazione", settings::APPROVED)? {
            s.set_suggestion_status(&url, settings::APPROVED)?;
        }
        Ok(n)
    })
    .await;
    match res {
        Ok(Ok(n)) => {
            state.jobs.lock().unwrap().suggestion_approved(&state.ctx);
            redirect(&back, "ok", &msg("site_refetched", &[("n", &n.to_string())]))
        }
        Ok(Err(e)) => redirect(&back, "err", &e.to_string()),
        Err(e) => redirect(&back, "err", &e.to_string()),
    }
}
