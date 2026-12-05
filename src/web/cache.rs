//! Copia cache: il testo archiviato di una pagina, con le parole cercate evidenziate.

use super::state::AppState;
use super::layout::{error_page, footer, page, simple_header};
use super::prefs::Prefs;
use super::util::{esc, fmt_date};
use crate::search::Engine;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Deserialize)]
pub(crate) struct CacheParams {
    pub(crate) id: u64,
    pub(crate) q: Option<String>,
}

/// Mette in evidenza nel testo le parole della ricerca.
pub(crate) fn highlight(e: &Engine, text: &str, terms: &[String]) -> String {
    if terms.is_empty() {
        return esc(text);
    }
    let mut out = String::with_capacity(text.len() + 64);
    for w in text.split_word_bounds() {
        let hit = w.chars().any(char::is_alphanumeric) && e.tokens(w).iter().any(|t| terms.contains(t));
        if hit {
            out.push_str(&format!("<mark>{}</mark>", esc(w)));
        } else {
            out.push_str(&esc(w));
        }
    }
    out
}

pub(crate) async fn cache(State(app): State<Arc<AppState>>, headers: HeaderMap, Query(c): Query<CacheParams>) -> Response {
    let e = app.engine();
    let prefs = Prefs::from_headers(&headers);
    let e2 = e.clone();
    let doc = match tokio::task::spawn_blocking(move || e2.cached(c.id)).await {
        Ok(Ok(Some(d))) => d,
        Ok(Ok(None)) => return error_page(&prefs, "Questa pagina non è più nell'indice."),
        Ok(Err(err)) => return error_page(&prefs, &err.to_string()),
        Err(err) => return error_page(&prefs, &err.to_string()),
    };
    let q = c.q.unwrap_or_default();
    let pq = crate::search::ParsedQuery::parse(&q);
    let terms: Vec<String> = pq.words().iter().flat_map(|w| e.tokens(w)).collect();
    let mut paras = String::new();
    for line in doc.body.lines().take(4000) {
        paras.push_str(&format!("<p>{}</p>", highlight(&e, line, &terms)));
    }
    let published = doc.published.map(|t| format!(" Pubblicata il {}.", fmt_date(t))).unwrap_or_default();
    let words_note = if terms.is_empty() {
        String::new()
    } else {
        format!("<p>Le parole cercate sono evidenziate: {}.</p>", esc(&pq.words().join(", ")))
    };
    let body = format!(
        r#"{}<div class="cachebar"><div class="wrap"><p>Questa è la copia del testo di <a href="{}">{}</a> archiviata da Scandaglio il {}.{published} La pagina attuale potrebbe essere cambiata.</p>{words_note}</div></div>
<article class="wrap cachetext" lang="{}"><h1>{}</h1>{paras}</article>{}"#,
        simple_header(),
        esc(&doc.url),
        esc(&doc.url),
        fmt_date(doc.fetched),
        esc(&doc.lang),
        esc(&doc.title),
        footer()
    );
    page(&format!("Copia cache: {} · Scandaglio", doc.title), &prefs, &body, "").into_response()
}
