//! Panoramica AI in cima ai risultati, in streaming: la pagina la chiede dopo
//! il caricamento (la ricerca non aspetta il modello) e il testo compare man
//! mano. Le domande successive ("Chiedi qualsiasi cosa") continuano la
//! conversazione con fonti cercate di nuovo. Limite al minuto e piccola cache.

use super::ai_box::{source_cards, Card};
use super::prefs::Prefs;
use super::state::AppState;
use crate::ai::markdown::{self, Cite};
use crate::ai::prompt::Turn;
use crate::ai::{self, Source};
use crate::i18n::L;
use crate::search::SearchOptions;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::sse::{Event, Sse};
use axum::Json;
use serde::Deserialize;
use std::collections::HashMap;
use std::convert::Infallible;
use std::sync::{Arc, Mutex};
use std::time::Instant;
use tokio::sync::mpsc;

#[derive(Default)]
pub struct AiState {
    /// Inizio del minuto corrente e risposte date in quel minuto.
    window: Mutex<(Option<Instant>, u32)>,
    /// Prima risposta per (lingua, domanda): fonti, HTML e testo.
    cache: Mutex<HashMap<String, (String, String, String)>>,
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

#[derive(Deserialize)]
pub(crate) struct AiParams {
    q: String,
}

/// Domanda successiva: il testo nuovo e i turni precedenti.
#[derive(Deserialize)]
pub(crate) struct FollowUp {
    q: String,
    #[serde(default)]
    history: Vec<Turn>,
}

type Stream = Sse<futures_util::stream::BoxStream<'static, Result<Event, Infallible>>>;

fn to_sse(rx: mpsc::UnboundedReceiver<Event>) -> Stream {
    let s = futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|e| (Ok(e), rx)) });
    Sse::new(Box::pin(s) as futures_util::stream::BoxStream<'static, _>)
}

/// Le fonti: i primi risultati della domanda. Per una domanda successiva, prima
/// quelli della prima domanda insieme a questa (il contesto), poi quelli della
/// domanda da sola, senza ripetizioni.
fn find_sources(app: &AppState, q: &str, first: Option<&str>) -> (Vec<Source>, Vec<Card>) {
    let e = app.engine();
    let opts = SearchOptions::default();
    let hits = |query: &str| e.search(query, &opts).map(|r| r.hits).unwrap_or_default();
    let mut list = match first {
        Some(f) => {
            let mut v: Vec<_> = hits(&format!("{f} {q}")).into_iter().take(3).collect();
            for h in hits(q) {
                if v.len() < 5 && !v.iter().any(|x| x.id == h.id) {
                    v.push(h);
                }
            }
            v
        }
        None => hits(q),
    };
    list.truncate(5);
    let (mut sources, mut cards) = (Vec::new(), Vec::new());
    for h in &list {
        let Ok(Some(c)) = e.cached(h.id) else { continue };
        let snippet: String = c.body.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(170).collect();
        cards.push(Card { title: c.title.clone(), url: c.url.clone(), site: h.host.trim_start_matches("www.").to_string(), snippet, thumb: e.thumb_of(h.id) });
        sources.push(Source { title: c.title, url: c.url, text: c.body });
    }
    (sources, cards)
}

/// Genera la risposta mandando gli eventi: sources (HTML), html (testo finora), done (testo), error.
async fn produce(app: Arc<AppState>, l: L, q: String, history: Vec<Turn>, tx: mpsc::UnboundedSender<Event>) {
    let conf = crate::config::current();
    let cfg = &conf.ai;
    let send = |ev: &str, data: String| tx.send(Event::default().event(ev).data(data)).is_ok();
    let key = format!("{}\u{1}{q}", l.code());
    if history.is_empty() {
        let hit = app.ai_state.cache.lock().unwrap().get(&key).cloned();
        if let Some((src, html, text)) = hit {
            send("sources", src);
            send("html", html);
            send("done", serde_json::json!({ "text": text }).to_string());
            return;
        }
    }
    if !app.ai_state.allow(cfg.max_per_minute) {
        send("error", l.t("ai.busy").into());
        return;
    }
    let first = history.first().map(|t| t.q.clone());
    let (a2, q2) = (app.clone(), q.clone());
    let (sources, cards) = tokio::task::spawn_blocking(move || find_sources(&a2, &q2, first.as_deref())).await.unwrap_or_default();
    let src_html = source_cards(&cards, l);
    send("sources", src_html.clone());
    let cites: Vec<(String, String)> = cards.iter().map(|c| (c.url.clone(), c.site.clone())).collect();
    let (ttx, mut trx) = mpsc::unbounded_channel::<String>();
    let lang = format!("{} ({})", l.name(), l.code());
    let (cfg2, q3) = (cfg.clone(), q.clone());
    let task = tokio::spawn(async move { ai::stream(&cfg2, &history, &q3, &lang, &sources, &ttx).await });
    let mut text = String::new();
    let render = |t: &str| {
        let c: Vec<Cite> = cites.iter().map(|(u, s)| Cite { url: u, site: s }).collect();
        markdown::render(t, &c)
    };
    while let Some(piece) = trx.recv().await {
        text.push_str(&piece);
        if !send("html", render(&text)) {
            task.abort();
            return;
        }
    }
    match task.await {
        Ok(Ok(full)) => {
            let html = render(&full);
            send("html", html.clone());
            send("done", serde_json::json!({ "text": full }).to_string());
            if key.len() < 400 {
                let mut cache = app.ai_state.cache.lock().unwrap();
                if cache.len() > 200 {
                    cache.clear();
                }
                cache.insert(key, (src_html, html, full));
            }
        }
        Ok(Err(err)) => {
            tracing::warn!("risposta AI: {err:#}");
            send("error", l.t("ai.unavailable").into());
        }
        Err(_) => {}
    }
}

fn start(app: Arc<AppState>, l: L, q: &str, history: Vec<Turn>) -> Stream {
    let (tx, rx) = mpsc::unbounded_channel();
    let q: String = q.trim().chars().take(300).collect();
    if !crate::config::current().ai.enabled || q.is_empty() {
        let _ = tx.send(Event::default().event("error").data(l.t("ai.off")));
    } else {
        tokio::spawn(produce(app, l, q, history, tx));
    }
    to_sse(rx)
}

/// Prima risposta, per la domanda della pagina.
pub(crate) async fn ai_answer(State(app): State<Arc<AppState>>, headers: HeaderMap, Query(p): Query<AiParams>) -> Stream {
    let l = Prefs::from_headers(&headers).l;
    start(app, l, &p.q, vec![])
}

/// Domanda successiva nella conversazione.
pub(crate) async fn ai_follow(State(app): State<Arc<AppState>>, headers: HeaderMap, Json(f): Json<FollowUp>) -> Stream {
    let l = Prefs::from_headers(&headers).l;
    start(app, l, &f.q, f.history.into_iter().take(6).collect())
}

/// Voto alla risposta (utile o no), annotato in data/ai-voti.jsonl.
#[derive(Deserialize)]
pub(crate) struct Vote {
    q: String,
    up: bool,
}

pub(crate) async fn ai_vote(State(app): State<Arc<AppState>>, Json(v): Json<Vote>) -> &'static str {
    let line = serde_json::json!({ "at": chrono::Utc::now().timestamp(), "q": v.q.chars().take(300).collect::<String>(), "up": v.up }).to_string();
    let path = app.data.join("ai-voti.jsonl");
    let _ = tokio::task::spawn_blocking(move || {
        use std::io::Write;
        std::fs::OpenOptions::new().create(true).append(true).open(path).and_then(|mut f| writeln!(f, "{line}"))
    })
    .await;
    "ok"
}
