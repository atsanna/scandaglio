//! Risposta AI in cima ai risultati, chiesta dalla pagina dopo il caricamento
//! (la ricerca non aspetta il modello). Limite al minuto e piccola cache.

use super::prefs::Prefs;
use super::state::AppState;
use super::util::esc;
use crate::ai::{self, Source};
use crate::i18n::L;
use crate::search::SearchOptions;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::Json;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Instant;

#[derive(Default)]
pub struct AiState {
    /// Inizio del minuto corrente e risposte date in quel minuto.
    window: Mutex<(Option<Instant>, u32)>,
    cache: Mutex<HashMap<String, AiReply>>,
}

#[derive(Deserialize)]
pub(crate) struct AiParams {
    q: String,
}

#[derive(Serialize, Clone)]
pub(crate) struct AiReply {
    /// HTML sicuro: testo escapato, citazioni [n] come link alle fonti.
    html: String,
    error: Option<String>,
}

impl AiState {
    fn allow(&self, per_minute: u32) -> bool {
        let mut w = self.window.lock().unwrap();
        let now = Instant::now();
        if w.0.is_none_or(|t| now.duration_since(t).as_secs() >= 60) {
            *w = (Some(now), 0);
        }
        w.1 += 1;
        w.1 <= per_minute
    }
}

/// Testo del modello → HTML: tutto escapato, poi [n] diventa un link alla fonte n.
fn render(text: &str, urls: &[String]) -> String {
    let mut out = esc(text).replace('\n', "<br>");
    for (i, u) in urls.iter().enumerate().rev() {
        let mark = format!("[{}]", i + 1);
        out = out.replace(&mark, &format!(r#"<a href="{}" class="cite">{mark}</a>"#, esc(u)));
    }
    out
}

pub(crate) async fn ai_answer(State(app): State<Arc<AppState>>, headers: HeaderMap, Query(p): Query<AiParams>) -> Json<AiReply> {
    let fail = |m: &str| Json(AiReply { html: String::new(), error: Some(m.to_string()) });
    let l = Prefs::from_headers(&headers).l;
    let conf = crate::config::current();
    let cfg = &conf.ai;
    let q = p.q.trim().chars().take(300).collect::<String>();
    if !cfg.enabled || q.is_empty() {
        return fail(l.t("ai.off"));
    }
    // La stessa domanda ha una risposta per ogni lingua dell'interfaccia.
    let key = format!("{}\u{1}{q}", l.code());
    if let Some(r) = app.ai_state.cache.lock().unwrap().get(&key) {
        return Json(r.clone());
    }
    if !app.ai_state.allow(cfg.max_per_minute) {
        return fail(l.t("ai.busy"));
    }
    let e = app.engine();
    let q2 = q.clone();
    let sources = tokio::task::spawn_blocking(move || -> Vec<Source> {
        let Ok(res) = e.search(&q2, &SearchOptions::default()) else { return vec![] };
        res.hits
            .iter()
            .take(5)
            .filter_map(|h| e.cached(h.id).ok().flatten())
            .map(|c| Source { title: c.title, url: c.url, text: c.body })
            .collect()
    })
    .await
    .unwrap_or_default();
    let urls: Vec<String> = sources.iter().map(|s| s.url.clone()).collect();
    let lang = format!("{} ({})", l.name(), l.code());
    match ai::answer(cfg, &q, &lang, &sources).await {
        Ok(text) => {
            let reply = AiReply { html: render(&text, &urls), error: None };
            let mut cache = app.ai_state.cache.lock().unwrap();
            if cache.len() > 200 {
                cache.clear();
            }
            cache.insert(key, reply.clone());
            Json(reply)
        }
        Err(err) => {
            tracing::warn!("risposta AI: {err}");
            fail(l.t("ai.unavailable"))
        }
    }
}

/// Riquadro della risposta AI e script che la chiede; vuoto se l'AI è spenta.
pub(crate) fn ai_box(app: &AppState, q: &str, l: L) -> String {
    let _ = app;
    let conf = crate::config::current();
    let ai = &conf.ai;
    if !ai.enabled {
        return String::new();
    }
    let who = if ai.provider == "anthropic" { "Claude".to_string() } else { esc(&ai.model) };
    format!(
        r#"<section class="aibox" id="aibox" data-q="{}" aria-live="polite"><p class="ah">{}</p><div class="ab">{}</div></section>
<script>{{const b=document.getElementById('aibox');fetch('/ai?q='+encodeURIComponent(b.dataset.q)).then(r=>r.json()).then(j=>{{const d=b.querySelector('.ab');if(j.error){{b.remove();return}}d.innerHTML=j.html}}).catch(()=>b.remove())}}</script>"#,
        esc(q),
        l.f("ai.disclaimer", &[("who", &who)]),
        l.t("ai.preparing")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn citazioni_e_escape() {
        let h = render("Roma è la capitale [1] <b>vero</b> [2]", &["https://a.it".into(), "https://b.it".into()]);
        assert!(h.contains(r#"<a href="https://a.it" class="cite">[1]</a>"#));
        assert!(h.contains("&lt;b&gt;vero&lt;/b&gt;"));
    }
}
