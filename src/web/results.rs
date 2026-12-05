//! Pagina dei risultati e pagine simili.

use super::state::AppState;
use super::layout::{error_page, header, page, simple_header, footer, SEARCH_ICON};
use super::params::{options, Params};
use super::prefs::Prefs;
use super::ai::ai_box;
use super::cards::{answer_card, aside, featured_card};
use super::verticals::{image_grid, tabs};
use crate::search::Vertical;
use super::enrich::{questions_block, rich_line, sitelinks_block};
use super::tools::{tools_bar, with_operator};
use super::util::{capitalize, enc, esc, fmt_date, fmt_int, monogram};
use crate::search::{Engine, Results};
use crate::text::lang_name;
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Redirect, Response};
use std::sync::Arc;

pub(crate) fn result_list(p: &Params, prefs: &Prefs, res: &Results) -> String {
    let q = p.q();
    let target = if prefs.new_tab { r#" target="_blank" rel="noopener""# } else { "" };
    let mut r = String::new();
    for (i, h) in res.hits.iter().enumerate() {
        if i == 3 {
            r.push_str(&questions_block(&res.questions, target));
        }
        let mut path = String::new();
        for c in &h.crumbs {
            path.push_str(&format!(" › {}", esc(c)));
        }
        let lang = if h.lang.is_empty() {
            String::new()
        } else {
            format!(r#"<span class="lang" title="{}">{}</span>"#, esc(&capitalize(lang_name(&h.lang))), esc(&h.lang))
        };
        let site_q = if q.trim().is_empty() { format!("site:{}", h.host) } else { with_operator(&q, "site", &h.host) };
        let cache = if q.trim().is_empty() { format!("/cache?id={}", h.id) } else { format!("/cache?id={}&q={}", h.id, enc(&q)) };
        let menu = format!(
            r#"<details class="dd more"><summary aria-label="Altre opzioni per questo risultato">⋮</summary><div class="menu"><a href="{}">Copia cache</a><a href="/search?simili={}">Pagine simili</a><a href="{}">Altri risultati da {}</a></div></details>"#,
            esc(&cache),
            h.id,
            esc(&p.same(&site_q)),
            esc(h.host.trim_start_matches("www."))
        );
        let date = h.published.map(|t| format!(r#"<span class="date">{}</span> — "#, fmt_date(t))).unwrap_or_default();
        r.push_str(&format!(
            r#"<article class="hit"><div class="crumb">{}<span class="path"><span class="host">{}</span>{path}</span>{lang}{menu}</div><h3><a href="{}"{target}>{}</a></h3>{}<p class="snip">{date}{}</p>{}{}</article>"#,
            monogram(&h.host),
            esc(h.host.trim_start_matches("www.")),
            esc(&h.url),
            esc(&h.title),
            h.thumb.as_ref().map(|t| format!(r#"<img class="thumb" src="{}" alt="" loading="lazy" onerror="this.remove()">"#, esc(t))).unwrap_or_default(),
            h.snippet_html,
            h.rich.as_ref().map(rich_line).unwrap_or_default(),
            sitelinks_block(&h.sitelinks, target)
        ));
    }
    if res.hits.len() <= 3 {
        r.push_str(&questions_block(&res.questions, target));
    }
    r
}

pub(crate) fn pager(res: &Results, link: &dyn Fn(usize) -> String) -> String {
    if res.pages <= 1 {
        return String::new();
    }
    let mut r = String::from(r#"<nav class="pager" aria-label="Pagine dei risultati">"#);
    let a = |n: usize, label: &str| format!(r#"<a href="{}">{label}</a>"#, esc(&link(n)));
    if res.page > 1 {
        r.push_str(&a(res.page - 1, "‹ Indietro"));
    }
    let lo = res.page.saturating_sub(4).max(1);
    let hi = (lo + 9).min(res.pages);
    for n in lo..=hi {
        if n == res.page {
            r.push_str(&format!(r#"<span class="cur" aria-current="page">{n}</span>"#));
        } else {
            r.push_str(&a(n, &n.to_string()));
        }
    }
    if res.page < res.pages {
        r.push_str(&a(res.page + 1, "Avanti ›"));
    }
    r.push_str("</nav>");
    r
}

pub(crate) fn meta_line(res: &Results) -> String {
    if res.total == 0 {
        return String::new();
    }
    let label = if res.total == 1 { "risultato" } else { "risultati" };
    let secs = format!("{:.3}", res.took_ms / 1000.0).replace('.', ",");
    let pg = if res.page > 1 { format!(", pagina {}", res.page) } else { String::new() };
    format!(r#"<p class="meta">Circa {} {label} in {secs} secondi{pg}</p>"#, fmt_int(res.total as u64))
}

pub(crate) async fn search(State(app): State<Arc<AppState>>, headers: HeaderMap, Query(p): Query<Params>) -> Response {
    let e = app.engine();
    let prefs = Prefs::from_headers(&headers);
    if let Some(id) = p.simili {
        return similar_page(e, prefs, p, id).await;
    }
    let q = p.q();
    if q.trim().is_empty() {
        return Redirect::to("/").into_response();
    }
    let opts = options(&p, &prefs);
    let (e2, q2) = (e.clone(), q.clone());
    let res = match tokio::task::spawn_blocking(move || e2.search(&q2, &opts)).await {
        Ok(Ok(r)) => r,
        Ok(Err(err)) => return error_page(&prefs, &err.to_string()),
        Err(err) => return error_page(&prefs, &err.to_string()),
    };

    let mut r = meta_line(&res);
    if let Some(s) = &res.suggestion {
        r.push_str(&format!(r#"<p class="note spell">Forse cercavi: <a href="{}">{}</a></p>"#, esc(&p.same(s)), esc(s)));
    }
    if res.semantic_only {
        r.push_str(r#"<p class="note warn">Nessuna pagina contiene le parole cercate. Ecco pagine dal significato affine, trovate con la ricerca semantica.</p>"#);
    }
    if res.partial {
        r.push_str(r#"<p class="note warn">Nessuna pagina contiene tutte le parole cercate. Ecco quelle che ne contengono alcune.</p>"#);
    }
    r.push_str(&answer_card(&res));
    if res.page == 1 && res.answer.is_none() && p.vertical() == Vertical::All && !res.hits.is_empty() {
        r.push_str(&ai_box(&app, &q));
    }
    r.push_str(&featured_card(&res));
    if res.hits.is_empty() && res.answer.is_none() {
        let mut tips = String::from("<li>Controlla l'ortografia.</li><li>Prova parole diverse o più generiche.</li><li>Usa meno parole.</li>");
        if p.t().is_some() || p.lr().is_some() || p.verbatim() {
            tips.push_str(&format!(r#"<li><a href="{}">Togli i filtri degli Strumenti</a>.</li>"#, esc(&p.url(&q, None, None, false))));
        }
        r.push_str(&format!(r#"<div class="empty"><p>Nessuna pagina corrisponde a <b>{}</b>.</p><ul>{tips}</ul></div>"#, esc(&q)));
    }
    if p.vertical() == Vertical::Images {
        let target = if prefs.new_tab { r#" target="_blank" rel="noopener""# } else { "" };
        r.push_str(&image_grid(&res, target));
    } else {
        r.push_str(&result_list(&p, &prefs, &res));
    }
    if !res.related.is_empty() {
        r.push_str(r#"<section class="related"><h2>Ricerche correlate</h2><div>"#);
        for rel in &res.related {
            let extra = rel.strip_prefix(q.trim()).unwrap_or(rel).trim();
            r.push_str(&format!(
                r#"<a href="{}">{SEARCH_ICON}<span>{} <b>{}</b></span></a>"#,
                esc(&p.same(rel)),
                esc(q.trim()),
                esc(extra)
            ));
        }
        r.push_str("</div></section>");
    }
    let p2 = p.clone();
    r.push_str(&pager(&res, &move |n| format!("{}&p={n}", p2.same(&p2.q()))));

    let body = format!(
        r#"{}<div class="wrap layout"><main class="res">{r}</main>{}</div>{}"#,
        header(&p, &(tabs(&p) + &tools_bar(&p, &e, Some(&res)))),
        aside(&p, &res),
        footer()
    );
    page(&format!("{q} · Scandaglio"), &prefs, &body, "").into_response()
}

pub(crate) async fn similar_page(e: Arc<Engine>, prefs: Prefs, p: Params, id: u64) -> Response {
    let opts = options(&p, &prefs);
    let e2 = e.clone();
    let found = match tokio::task::spawn_blocking(move || e2.similar(id, &opts)).await {
        Ok(Ok(r)) => r,
        Ok(Err(err)) => return error_page(&prefs, &err.to_string()),
        Err(err) => return error_page(&prefs, &err.to_string()),
    };
    let Some((title, res)) = found else {
        return error_page(&prefs, "Questa pagina non è più nell'indice.");
    };
    let mut r = format!(r#"<p class="simhead">Pagine simili a <b>{}</b></p>"#, esc(&title));
    r.push_str(&meta_line(&res));
    if res.hits.is_empty() {
        r.push_str(r#"<div class="empty"><p>Nessuna pagina abbastanza simile nell'indice.</p></div>"#);
    }
    r.push_str(&result_list(&p, &prefs, &res));
    r.push_str(&pager(&res, &move |n| format!("/search?simili={id}&p={n}")));
    let body = format!(
        r#"{}<div class="wrap layout"><main class="res">{r}</main></div>{}"#,
        simple_header(),
        footer()
    );
    page(&format!("Pagine simili a {title} · Scandaglio"), &prefs, &body, "").into_response()
}
