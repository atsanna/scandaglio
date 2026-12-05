//! Siti: elenco con pagine archiviate e indicizzate, PageRank e peso; dettaglio di un sito.

use super::data;
use super::layout::{fmt_time, shell};
use super::AdminState;
use crate::search::Boosts;
use crate::text::lang_name;
use crate::web::{esc, fmt_int};
use axum::extract::{Query, State};
use axum::response::Html;
use serde::Deserialize;
use std::sync::Arc;

#[derive(Deserialize)]
pub struct ListParams {
    q: Option<String>,
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn weight_cell(w: f32) -> String {
    match w {
        w if w <= 0.0 => r#"<span class="st st-esclusa">escluso</span>"#.into(),
        w if (w - 1.0).abs() < f32::EPSILON => r#"<span class="muted">1</span>"#.into(),
        w => format!(r#"<span class="st st-promosso">× {}</span>"#, format!("{w}").replace('.', ",")),
    }
}

pub async fn list(State(state): State<Arc<AdminState>>, Query(p): Query<ListParams>) -> Html<String> {
    let q = p.q.unwrap_or_default();
    let st = state.clone();
    let q2 = q.clone();
    let body = tokio::task::spawn_blocking(move || render_list(&st, &q2)).await.unwrap_or_else(|e| e.to_string());
    shell("Siti", "/siti", &body, None)
}

fn render_list(state: &AdminState, q: &str) -> String {
    let rows = data::open_ro(&state.crawl_db())
        .ok()
        .flatten()
        .and_then(|c| data::sites(&c, q.trim(), 300).ok())
        .unwrap_or_default();
    let stats = state.engine().and_then(|e| e.site_stats().ok()).unwrap_or_default();
    let boosts = Boosts::load(&state.ctx.data).unwrap_or_default();
    let mut t = String::new();
    for r in &rows {
        let s = stats.get(&r.host).copied().unwrap_or_default();
        t.push_str(&format!(
            r#"<tr><td><a href="/sito?h={}">{}</a></td><td>{}</td><td class="n">{}</td><td class="n">{}</td><td class="n">{:.2}</td><td>{}</td><td>{}</td><td><a class="btn small" href="/pesi?site={}">Peso</a></td></tr>"#,
            enc(&r.host),
            esc(&r.host),
            esc(lang_name(&r.lang)),
            fmt_int(r.pages as u64),
            fmt_int(s.docs),
            s.avg_pagerank,
            weight_cell(boosts.weight_for(&r.host)),
            fmt_time(r.last_fetch),
            enc(r.host.trim_start_matches("www.")),
        ));
    }
    format!(
        r#"<h1>Siti</h1>
<form class="inline" method="get" action="/siti"><input type="search" name="q" value="{}" placeholder="Filtra per nome, per esempio wikipedia" aria-label="Filtra i siti"><button class="btn" type="submit">Filtra</button></form>
<p class="sub">{} siti mostrati, ordinati per pagine archiviate. Il PageRank è normalizzato: 1 è la media dell'indice.</p>
<div class="scroll"><table class="grid"><thead><tr><th>Sito</th><th>Lingua</th><th class="n">Archiviate</th><th class="n">Nell'indice</th><th class="n">PageRank medio</th><th>Peso</th><th>Ultimo scaricamento</th><th></th></tr></thead>
<tbody>{t}</tbody></table></div>"#,
        esc(q),
        rows.len()
    )
}

#[derive(Deserialize)]
pub struct DetailParams {
    h: String,
}

pub async fn detail(State(state): State<Arc<AdminState>>, Query(p): Query<DetailParams>) -> Html<String> {
    let st = state.clone();
    let host = p.h.clone();
    let body = tokio::task::spawn_blocking(move || render_detail(&st, &host)).await.unwrap_or_else(|e| e.to_string());
    shell(&p.h, "/siti", &body, None)
}

fn render_detail(state: &AdminState, host: &str) -> String {
    let Some(c) = data::open_ro(&state.crawl_db()).ok().flatten() else {
        return "<h1>Archivio non trovato</h1>".into();
    };
    let pages = data::site_pages(&c, host, 500).unwrap_or_default();
    let (queued, skipped, dup) = data::site_status(&c, host).unwrap_or_default();
    let s = state.engine().and_then(|e| e.site_stats().ok()).and_then(|m| m.get(host).copied()).unwrap_or_default();
    let w = Boosts::load(&state.ctx.data).unwrap_or_default().weight_for(host);
    let public = &state.ctx.server_addr;
    let mut t = String::new();
    for p in &pages {
        let date = if p.published > 0 { fmt_time(p.published) } else { "—".into() };
        t.push_str(&format!(
            r#"<tr><td><a href="{}" rel="noopener">{}</a><div class="muted small">{}</div></td><td>{}</td><td>{}</td><td>{}</td><td><a href="http://{}/cache?id={}">cache</a></td></tr>"#,
            esc(&p.url),
            esc(if p.title.is_empty() { &p.url } else { &p.title }),
            esc(&p.url),
            esc(&p.lang),
            date,
            fmt_time(p.fetched_at),
            esc(public),
            p.id
        ));
    }
    format!(
        r#"<p><a href="/siti">‹ Tutti i siti</a></p><h1>{}</h1>
<div class="figs"><div><b>{}</b><span>archiviate</span></div><div><b>{}</b><span>nell'indice</span></div><div><b>{:.2}</b><span>PageRank medio</span></div><div><b>{}</b><span>in coda</span></div><div><b>{}</b><span>scartate / duplicate</span></div><div><b>{}</b><span>peso</span></div></div>
<p><a class="btn" href="/pesi?site={}">Cambia il peso</a></p>
<div class="scroll"><table class="grid"><thead><tr><th>Pagina</th><th>Lingua</th><th>Pubblicata</th><th>Scaricata</th><th></th></tr></thead><tbody>{t}</tbody></table></div>"#,
        esc(host),
        fmt_int(pages.len() as u64),
        fmt_int(s.docs),
        s.avg_pagerank,
        fmt_int(queued as u64),
        fmt_int((skipped + dup) as u64),
        weight_cell(w),
        enc(host.trim_start_matches("www.")),
    )
}
