//! API JSON, completamento e Mi sento fortunato.

use super::params::{options, Params};
use super::prefs::Prefs;
use super::state::AppState;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Json, Redirect, Response};
use serde::Deserialize;
use std::sync::Arc;

pub(crate) async fn lucky(State(app): State<Arc<AppState>>, headers: HeaderMap, Query(p): Query<Params>) -> Response {
    let e = app.engine();
    let prefs = Prefs::from_headers(&headers);
    let q = p.q();
    if q.trim().is_empty() {
        return Redirect::to("/").into_response();
    }
    let opts = options(&p, &prefs);
    let q2 = q.clone();
    match tokio::task::spawn_blocking(move || e.search(&q2, &opts)).await {
        Ok(Ok(r)) if !r.hits.is_empty() => Redirect::to(&r.hits[0].url).into_response(),
        _ => Redirect::to(&p.same(&q)).into_response(),
    }
}

#[derive(Deserialize)]
pub(crate) struct SuggestParams {
    pub(crate) q: Option<String>,
}

pub(crate) async fn suggest(State(app): State<Arc<AppState>>, Query(s): Query<SuggestParams>) -> Json<Vec<String>> {
    let e = app.engine();
    let q = s.q.unwrap_or_default();
    if q.len() > 200 {
        return Json(vec![]);
    }
    Json(e.complete(&q))
}

pub(crate) async fn api(State(app): State<Arc<AppState>>, headers: HeaderMap, Query(p): Query<Params>) -> Response {
    let e = app.engine();
    let prefs = Prefs::from_headers(&headers);
    let opts = options(&p, &prefs);
    let q = p.q();
    match tokio::task::spawn_blocking(move || e.search(&q, &opts)).await {
        Ok(Ok(r)) => Json(r).into_response(),
        _ => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "errore").into_response(),
    }
}
