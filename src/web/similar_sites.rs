// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! «Similar sites» page: the sites whose topic is closest to the given one,
//! according to the mean semantic vectors of their pages.

use super::layout::{footer, header, page};
use super::params::Params;
use super::prefs::Prefs;
use super::state::AppState;
use super::util::{enc, esc, monogram};
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize)]
pub(crate) struct SimilarParams {
    h: String,
}

pub(crate) async fn similar_sites(State(app): State<Arc<AppState>>, headers: HeaderMap, Query(sp): Query<SimilarParams>) -> Response {
    let prefs = Prefs::from_headers(&headers);
    let l = prefs.l;
    let host: String = sp.h.trim().chars().take(253).collect();
    let e = app.engine();
    let h2 = host.clone();
    let list = tokio::task::spawn_blocking(move || e.similar_sites(&h2, 20)).await.unwrap_or_default();
    let mut r = format!(r#"<h1 class="pagetitle">{}</h1>"#, l.f("similar_sites.title", &[("host", &esc(host.trim_start_matches("www.")))]));
    if list.is_empty() {
        r.push_str(&format!(r#"<div class="empty"><p>{}</p></div>"#, l.t("similar_sites.none")));
    }
    for (h, sim) in &list {
        let pct = (sim.clamp(0.0, 1.0) * 100.0).round() as u32;
        r.push_str(&format!(
            r#"<article class="hit"><div class="crumb">{}<span class="path"><span class="host">{}</span></span></div><h3><a href="https://{}/" rel="noopener">{}</a></h3><p class="snip">{} · <a href="/search?q={}">{}</a></p></article>"#,
            monogram(h),
            esc(h.trim_start_matches("www.")),
            esc(h),
            esc(h.trim_start_matches("www.")),
            l.f("similar_sites.match", &[("pct", &pct)]),
            enc(&format!("site:{h}")),
            l.t("similar_sites.search_in")
        ));
    }
    let p = Params::default();
    let body = format!(r#"{}<div class="wrap layout"><main class="res">{r}</main></div>{}"#, header(&p, "", &prefs), footer(l));
    page(&l.f("similar_sites.title", &[("host", &host)]), &prefs, &body, super::layout::LOOK_SCRIPT).into_response()
}
