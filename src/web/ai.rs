// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! AI overview at the top of the results, streamed: the page requests it after
//! loading (the search does not wait for the model) and the text appears
//! progressively. Follow-up questions ("Ask anything") continue the
//! conversation with freshly searched sources. Per-minute limit and a small cache.

use super::ai_box::{source_cards, Card};
use super::prefs::Prefs;
use super::state::AppState;
use crate::ai::markdown::{self, Cite};
use crate::ai::prompt::Turn;
use crate::ai::{self, Source};
use crate::i18n::L;
use crate::profiles::Active;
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
    /// Start of the current minute and answers given in that minute.
    window: Mutex<(Option<Instant>, u32)>,
    /// First answer per (language, question): sources, HTML and text.
    /// Recent answers: sources (HTML), text (HTML), raw text, done (model and cited sources).
    cache: Mutex<HashMap<String, (String, String, String, String)>>,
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
    /// Ranking profile of the page results ("-" = none).
    pr: Option<String>,
}

/// Follow-up question: the new text and the previous turns.
#[derive(Deserialize)]
pub(crate) struct FollowUp {
    q: String,
    #[serde(default)]
    pr: Option<String>,
    #[serde(default)]
    history: Vec<Turn>,
}

type Stream = Sse<futures_util::stream::BoxStream<'static, Result<Event, Infallible>>>;

fn to_sse(rx: mpsc::UnboundedReceiver<Event>) -> Stream {
    let s = futures_util::stream::unfold(rx, |mut rx| async move { rx.recv().await.map(|e| (Ok(e), rx)) });
    Sse::new(Box::pin(s) as futures_util::stream::BoxStream<'static, _>)
}

/// Words that, in follow-up questions, do not say what the topic is.
const ASK_WORDS: &[&str] = &[
    "cosa", "dimmi", "dici", "dire", "sai", "puoi", "altro", "altra", "altri", "qualcos", "qualcosa", "ancora", "parlami", "spiega",
    "quale", "quali", "quando", "dove", "perché", "perche", "chi", "come", "mi", "ci", "di", "più", "meglio",
    "what", "tell", "about", "more", "else", "which", "when", "where", "why", "who", "how", "explain", "please",
    "quoi", "dis", "plus", "autre", "was", "noch", "mehr", "über", "qué", "dime", "otra", "algo", "conte", "mais",
];

/// The words that indicate the topic of the question (without stopwords or generic question words).
fn topic_words(q: &str) -> Vec<String> {
    q.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| w.chars().count() >= 3 && !crate::search::STOPWORDS.contains(w) && !ASK_WORDS.contains(w))
        .map(String::from)
        .collect()
}

/// The sources. First question: the top results. Follow-up question: the results
/// of the first question together with this one and then of this one alone, provided they
/// contain a word from the topic of the first question and one from this one ("which is the
/// most famous?" after "what are nuraghi" wants pages about famous nuraghi); if the
/// question has no topic words ("tell me more") or no page contains them,
/// those of the first question, which remain the context.
/// Sources of the first question: among the top results, first the encyclopedia article
/// on the topic (the one in the right-hand panel), then the pages in the searcher's
/// language; other languages only if those are not enough (at most one if there are already three).
fn first_sources(res: crate::search::Results, lang: &str) -> (Vec<crate::search::Hit>, Option<crate::search::Panel>) {
    let panel_url = res.panel.as_ref().map(|p| p.url.clone());
    let mut hits: Vec<_> = res.hits.into_iter().take(10).collect();
    // Stable order: panel article, same language, other languages.
    hits.sort_by_key(|h| (Some(&h.url) != panel_url.as_ref(), h.lang != lang));
    let same = hits.iter().filter(|h| h.lang == lang).count();
    let mut out = Vec::new();
    let mut others = 0;
    for h in hits {
        if out.len() >= 5 {
            break;
        }
        if h.lang != lang && Some(&h.url) != panel_url.as_ref() {
            if same >= 3 && others >= 1 {
                continue;
            }
            others += 1;
        }
        out.push(h);
    }
    // The panel article is not among the results: its summary serves as the first source.
    let panel = res.panel.filter(|p| !out.iter().any(|h| h.url == p.url));
    (out, panel)
}

fn find_sources(app: &AppState, q: &str, first: Option<&str>, profile: Option<Arc<Active>>, lang: &str) -> (Vec<Source>, Vec<Card>) {
    let e = app.engine();
    let opts = SearchOptions { profile, ..Default::default() };
    let hits = |query: &str| e.search(query, &opts).map(|r| r.hits).unwrap_or_default();
    let mut picked = Vec::new();
    let mut panel = None;
    match first {
        None => {
            if let Ok(res) = e.search(q, &opts) {
                let (h, p) = first_sources(res, lang);
                picked = h.into_iter().map(|h| (h, None)).collect();
                panel = p;
            }
        }
        Some(f) => {
            let words = topic_words(q);
            let topic = topic_words(f);
            if !words.is_empty() {
                let mut seen = std::collections::HashSet::new();
                for h in hits(&format!("{f} {q}")).into_iter().take(5).chain(hits(q)) {
                    if picked.len() >= 5 || !seen.insert(h.id) {
                        continue;
                    }
                    let Ok(Some(c)) = e.cached(h.id) else { continue };
                    let text = format!("{} {}", c.title, c.body).to_lowercase();
                    let on_topic = topic.is_empty() || topic.iter().any(|w| text.contains(w.as_str()));
                    if on_topic && words.iter().any(|w| text.contains(w.as_str())) {
                        picked.push((h, Some(c)));
                    }
                }
            }
            if picked.is_empty() {
                picked = hits(f).into_iter().take(5).map(|h| (h, None)).collect();
            }
        }
    }
    let (mut sources, mut cards) = (Vec::new(), Vec::new());
    if let Some(p) = panel {
        let site = url::Url::parse(&p.url).ok().and_then(|u| u.host_str().map(|h| h.trim_start_matches("www.").to_string())).unwrap_or_default();
        cards.push(Card { title: p.title.clone(), url: p.url.clone(), site, snippet: p.summary.chars().take(170).collect(), thumb: None });
        sources.push(Source { title: p.title, url: p.url, text: p.summary });
    }
    for (h, c) in picked {
        let Some(c) = c.or_else(|| e.cached(h.id).ok().flatten()) else { continue };
        let snippet: String = c.body.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(170).collect();
        cards.push(Card { title: c.title.clone(), url: c.url.clone(), site: h.host.trim_start_matches("www.").to_string(), snippet, thumb: e.thumb_of(h.id) });
        sources.push(Source { title: c.title, url: c.url, text: c.body });
    }
    (sources, cards)
}

/// Numbers of the sources cited in the text ([2], [1][3]).
fn cited(text: &str, n: usize) -> Vec<usize> {
    let mut out = Vec::new();
    for part in text.split('[').skip(1) {
        if let Some(Ok(k)) = part.split_once(']').map(|(d, _)| d.trim().parse::<usize>()) {
            if (1..=n).contains(&k) && !out.contains(&k) {
                out.push(k);
            }
        }
    }
    out.sort_unstable();
    out
}

/// Generates the answer by sending the events: sources (HTML), html (text so far), done (text), error.
async fn produce(app: Arc<AppState>, l: L, q: String, history: Vec<Turn>, profile: Option<Arc<Active>>, tx: mpsc::UnboundedSender<Event>) {
    let conf = crate::config::current();
    let cfg = &conf.ai;
    let send = |ev: &str, data: String| tx.send(Event::default().event(ev).data(data)).is_ok();
    let key = format!("{}\u{1}{q}\u{1}{profile:?}", l.code());
    if history.is_empty() {
        let hit = app.ai_state.cache.lock().unwrap().get(&key).cloned();
        if let Some((src, html, _, done)) = hit {
            send("sources", src);
            send("html", html);
            send("done", done);
            return;
        }
    }
    if !app.ai_state.allow(cfg.max_per_minute) {
        send("error", l.t("ai.busy").into());
        return;
    }
    let first = history.first().map(|t| t.q.clone());
    let (a2, q2) = (app.clone(), q.clone());
    let (sources, cards) = tokio::task::spawn_blocking(move || {
        let is_first = first.is_none();
        let (mut sources, mut cards) = find_sources(&a2, &q2, first.as_deref(), profile, l.code());
        // First question about a place or a point of interest («bar vittoria nocera
        // inferiore»): the map card is the first source, even if no
        // web page talks about it.
        if is_first {
            if let Some((title, url, text)) = super::maps::ai_place(&a2.data, &q2, l) {
                cards.insert(0, Card { title: title.clone(), url: url.clone(), site: l.t("ai.map_source").to_string(), snippet: text.chars().take(170).collect(), thumb: None });
                sources.insert(0, Source { title, url, text });
            }
        }
        (sources, cards)
    })
    .await
    .unwrap_or_default();
    let src_html = source_cards(&cards, l);
    send("sources", src_html.clone());
    let cites: Vec<(String, String)> = cards.iter().map(|c| (super::offline::target(&c.url), c.site.clone())).collect();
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
            // Once the answer is complete only the cited sources remain, in numeric order.
            let used = cited(&full, cards.len());
            let src_html = if used.is_empty() || used.len() == cards.len() {
                src_html
            } else {
                let kept: Vec<Card> = used.iter().map(|k| cards[k - 1].clone()).collect();
                let h = source_cards(&kept, l);
                send("sources", h.clone());
                h
            };
            // Model and cited sources come back with the vote (data/ai-voti.jsonl), so the
            // administration can tell whether a «not helpful» answer came from the model or the sources.
            let urls: Vec<&str> = if used.is_empty() { cards.iter().map(|c| c.url.as_str()).collect() } else { used.iter().map(|k| cards[k - 1].url.as_str()).collect() };
            let done = serde_json::json!({ "text": full, "model": format!("{} · {}", cfg.provider, cfg.model), "sources": urls }).to_string();
            send("done", done.clone());
            if key.len() < 400 {
                let mut cache = app.ai_state.cache.lock().unwrap();
                if cache.len() > 200 {
                    cache.clear();
                }
                cache.insert(key, (src_html, html, full, done));
            }
        }
        Ok(Err(err)) => {
            tracing::warn!("AI answer: {err:#}");
            send("error", l.t("ai.unavailable").into());
        }
        Err(_) => {}
    }
}

fn start(app: Arc<AppState>, l: L, q: &str, history: Vec<Turn>, profile: Option<Arc<Active>>) -> Stream {
    let (tx, rx) = mpsc::unbounded_channel();
    let q: String = q.trim().chars().take(300).collect();
    if !crate::config::current().ai.enabled || q.is_empty() {
        let _ = tx.send(Event::default().event("error").data(l.t("ai.off")));
    } else {
        tokio::spawn(produce(app, l, q, history, profile, tx));
    }
    to_sse(rx)
}

/// First answer, for the page's question.
pub(crate) async fn ai_answer(State(app): State<Arc<AppState>>, headers: HeaderMap, Query(p): Query<AiParams>) -> Stream {
    let prefs = Prefs::from_headers(&headers);
    let profile = app.profile_for(p.pr.as_deref(), &prefs);
    start(app, prefs.l, &p.q, vec![], profile)
}

/// Follow-up question in the conversation.
pub(crate) async fn ai_follow(State(app): State<Arc<AppState>>, headers: HeaderMap, Json(f): Json<FollowUp>) -> Stream {
    let prefs = Prefs::from_headers(&headers);
    let profile = app.profile_for(f.pr.as_deref(), &prefs);
    start(app, prefs.l, &f.q, f.history.into_iter().take(6).collect(), profile)
}

/// Vote on the answer (helpful or not), recorded in data/ai-voti.jsonl.
/// Only the question, the vote, the time, the model and the cited sources: no address or cookies.
#[derive(Deserialize)]
pub(crate) struct Vote {
    q: String,
    up: bool,
    #[serde(default)]
    model: String,
    #[serde(default)]
    sources: Vec<String>,
}

pub(crate) async fn ai_vote(State(app): State<Arc<AppState>>, Json(v): Json<Vote>) -> &'static str {
    // They come from the browser: keep them short and only real addresses.
    let sources: Vec<String> = v.sources.into_iter().filter(|u| u.len() <= 500 && (u.starts_with("http://") || u.starts_with("https://") || u.starts_with("/maps"))).take(12).collect();
    let model: String = v.model.chars().take(100).collect();
    let line = serde_json::json!({ "at": chrono::Utc::now().timestamp(), "q": v.q.chars().take(300).collect::<String>(), "up": v.up, "model": model, "sources": sources }).to_string();
    let path = app.data.join("ai-voti.jsonl");
    let _ = tokio::task::spawn_blocking(move || {
        use std::io::Write;
        std::fs::OpenOptions::new().create(true).append(true).open(path).and_then(|mut f| writeln!(f, "{line}"))
    })
    .await;
    "ok"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topic_and_citations() {
        assert!(topic_words("Mi sai dire qualcos'altro?").is_empty());
        assert_eq!(topic_words("cosa mi dici di BIMopen"), vec!["bimopen"]);
        assert_eq!(cited("Uno [2]. Due [1][3] e [9] [2].", 5), vec![1, 2, 3]);
    }
}
