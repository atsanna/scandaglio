// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Results page and similar pages.

use super::state::AppState;
use super::layout::{error_page, header, page, simple_header, footer, SEARCH_ICON};
use super::params::{options, Params};
use super::prefs::Prefs;
use super::ai_box::{ai_box, sources_slot};
use super::cards::{answer_card, aside_with, featured_card};
use super::verticals::{image_grid, tabs};
use crate::search::Vertical;
use super::enrich::{questions_block, rich_line, sitelinks_block};
use super::profile_menu::profile_menu;
use super::tools::{tools_bar, with_operator};
use super::util::{capitalize, enc, esc, fmt_date, fmt_dec, fmt_int_l, lang_name_l, monogram};
use crate::i18n::L;
use crate::search::{Engine, Results};
use axum::extract::{Query, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Redirect, Response};
use std::sync::Arc;

pub(crate) fn result_list(p: &Params, prefs: &Prefs, res: &Results) -> String {
    let (q, l) = (p.q(), prefs.l);
    let target = if prefs.new_tab { r#" target="_blank" rel="noopener""# } else { "" };
    let mut r = String::new();
    for (i, h) in res.hits.iter().enumerate() {
        if i == 3 {
            r.push_str(&questions_block(&res.questions, target, l));
        }
        let mut path = String::new();
        for c in &h.crumbs {
            path.push_str(&format!(" › {}", esc(c)));
        }
        let lang = if h.lang.is_empty() {
            String::new()
        } else {
            format!(r#"<span class="lang" title="{}">{}</span>"#, esc(&capitalize(&lang_name_l(&h.lang, l))), esc(&h.lang))
        };
        let site_q = if q.trim().is_empty() { format!("site:{}", h.host) } else { with_operator(&q, "site", &h.host) };
        let cache = if q.trim().is_empty() { format!("/cache?id={}", h.id) } else { format!("/cache?id={}&q={}", h.id, enc(&q)) };
        let host = h.host.trim_start_matches("www.");
        // Note about third-party trackers, if the page's trackers were counted.
        let trackers = match h.trackers {
            Some(0) => format!("<p>{}</p>", l.t("results.trackers_none")),
            Some(n) => format!("<p>{}</p>", l.n("results.trackers", n as u64)),
            None => String::new(),
        };
        let menu = format!(
            r#"<details class="dd more"><summary aria-label="{}">⋮</summary><div class="menu"><a href="{}">{}</a><a href="/search?simili={}">{}</a><a href="/similar-sites?h={}">{}</a><a href="{}">{}</a>{trackers}</div></details>"#,
            esc(l.t("results.more_options")),
            esc(&cache),
            l.t("results.cached"),
            h.id,
            l.t("results.similar"),
            enc(&h.host),
            l.t("results.similar_sites"),
            esc(&p.same(&site_q)),
            l.f("results.more_from", &[("host", &esc(host))])
        );
        let date = h.published.map(|t| format!(r#"<span class="date">{}</span> — "#, fmt_date(t, l))).unwrap_or_default();
        // Entry from a Kiwix package whose file is kept: it can also be read from the file, without internet.
        let offline = super::offline::pill(&h.url).map(|u| format!(r#"<p class="offline"><a href="{}" title="{}">{}</a></p>"#, esc(&u), esc(l.t("results.offline_title")), l.t("results.offline"))).unwrap_or_default();
        r.push_str(&format!(
            r#"<article class="hit"><div class="crumb">{}<span class="path"><span class="host">{}</span>{path}</span>{lang}{menu}</div><h3><a href="{}"{target}>{}</a></h3>{}<p class="snip">{date}{}</p>{offline}{}{}</article>"#,
            monogram(&h.host),
            esc(host),
            esc(&super::offline::target(&h.url)),
            esc(&h.title),
            h.thumb.as_ref().map(|t| format!(r#"<img class="thumb" src="{}" alt="" loading="lazy" onerror="this.remove()">"#, esc(t))).unwrap_or_default(),
            h.snippet_html,
            h.rich.as_ref().map(|x| rich_line(x, l)).unwrap_or_default(),
            sitelinks_block(&h.sitelinks, target, l)
        ));
    }
    if res.hits.len() <= 3 {
        r.push_str(&questions_block(&res.questions, target, l));
    }
    r
}

pub(crate) fn pager(res: &Results, link: &dyn Fn(usize) -> String, l: L) -> String {
    if res.pages <= 1 {
        return String::new();
    }
    let mut r = format!(r#"<nav class="pager" aria-label="{}">"#, esc(l.t("results.pager")));
    let a = |n: usize, label: &str| format!(r#"<a href="{}">{label}</a>"#, esc(&link(n)));
    if res.page > 1 {
        r.push_str(&a(res.page - 1, l.t("results.prev")));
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
        r.push_str(&a(res.page + 1, l.t("results.next")));
    }
    r.push_str("</nav>");
    r
}

pub(crate) fn meta_line(res: &Results, l: L) -> String {
    if res.total == 0 {
        return String::new();
    }
    let key = if res.total == 1 { "results.about.one" } else { "results.about.other" };
    let secs = fmt_dec(res.took_ms / 1000.0, 3, l);
    let pg = if res.page > 1 { l.f("results.page_n", &[("n", &res.page)]) } else { String::new() };
    let line = l.f(key, &[("n", &fmt_int_l(res.total as u64, l)), ("secs", &secs)]);
    format!(r#"<p class="meta">{line}{pg}</p>"#)
}

/// Notes above the results: spelling correction, semantic search, partial results.
fn notes(p: &Params, res: &Results, l: L) -> String {
    let mut r = String::new();
    if let Some(s) = &res.suggestion {
        r.push_str(&format!(r#"<p class="note spell">{} <a href="{}">{}</a></p>"#, l.t("results.did_you_mean"), esc(&p.same(s)), esc(s)));
    }
    if res.semantic_only {
        r.push_str(&format!(r#"<p class="note warn">{}</p>"#, l.t("results.semantic_only")));
    }
    if res.partial {
        r.push_str(&format!(r#"<p class="note warn">{}</p>"#, l.t("results.partial")));
    }
    r
}

/// No results: tips and, if there are filters, the link to remove them.
fn empty_block(p: &Params, q: &str, l: L) -> String {
    let mut tips = String::new();
    for k in ["results.tip_spelling", "results.tip_words", "results.tip_fewer"] {
        tips.push_str(&format!("<li>{}</li>", l.t(k)));
    }
    if p.t().is_some() || p.lr().is_some() || p.verbatim() {
        tips.push_str(&format!(r#"<li><a href="{}">{}</a>.</li>"#, esc(&p.url(q, None, None, false)), l.t("results.tip_filters")));
    }
    format!(r#"<div class="empty"><p>{}</p><ul>{tips}</ul></div>"#, l.f("results.no_match", &[("q", &esc(q))]))
}

fn related_block(p: &Params, q: &str, res: &Results, l: L) -> String {
    if res.related.is_empty() {
        return String::new();
    }
    let mut r = format!(r#"<section class="related"><h2>{}</h2><div>"#, l.t("results.related"));
    for rel in &res.related {
        let extra = rel.strip_prefix(q.trim()).unwrap_or(rel).trim();
        r.push_str(&format!(r#"<a href="{}">{SEARCH_ICON}<span>{} <b>{}</b></span></a>"#, esc(&p.same(rel)), esc(q.trim()), esc(extra)));
    }
    r.push_str("</div></section>");
    r
}

pub(crate) async fn search(State(app): State<Arc<AppState>>, headers: HeaderMap, Query(p): Query<Params>) -> Response {
    let e = app.engine();
    let prefs = Prefs::from_headers(&headers);
    let l = prefs.l;
    if let Some(id) = p.simili {
        let profile = app.profile_for(p.pr(), &prefs);
        return similar_page(e, prefs, p, id, profile).await;
    }
    let q = p.q();
    if q.trim().is_empty() {
        return Redirect::to("/").into_response();
    }
    if let Some(to) = app.bang_target(&q, l.code()) {
        return Redirect::to(&to).into_response();
    }
    let profile = app.profile_for(p.pr(), &prefs);
    let current = profile.as_ref().map(|a| a.key().to_string());
    let opts = options(&p, &prefs, profile);
    let res = match app.search(q.clone(), opts).await {
        Ok(r) => r,
        Err(err) => return error_page(&prefs, &err.to_string()),
    };

    let mut r = meta_line(&res, l);
    r.push_str(&notes(&p, &res, l));
    r.push_str(&answer_card(&res, l));
    let show_ai = res.page == 1 && res.answer.is_none() && p.vertical() == Vertical::All && !res.hits.is_empty();
    if show_ai {
        r.push_str(&ai_box(&q, current.as_deref(), l));
    }
    r.push_str(&featured_card(&res, l));
    // In the Images tab the images count: also those found by content, without pages containing the words.
    let nothing = if p.vertical() == Vertical::Images { res.images.is_empty() } else { res.hits.is_empty() };
    if nothing && res.answer.is_none() {
        r.push_str(&empty_block(&p, &q, l));
    }
    if p.vertical() == Vertical::Images {
        let target = if prefs.new_tab { r#" target="_blank" rel="noopener""# } else { "" };
        r.push_str(&image_grid(&res, target));
    } else {
        r.push_str(&result_list(&p, &prefs, &res));
    }
    r.push_str(&related_block(&p, &q, &res, l));
    let p2 = p.clone();
    r.push_str(&pager(&res, &move |n| format!("{}&p={n}", p2.same(&p2.q())), l));

    let place = if res.page == 1 && p.vertical() == Vertical::All { super::maps::place_card(&app.data, &q, l) } else { None };
    let (place_html, place_script) = place.unwrap_or_default();
    let top = place_html + &if show_ai { sources_slot(l) } else { String::new() };
    let body = format!(
        r#"{}<div class="wrap layout"><main class="res">{r}</main>{}</div>{}"#,
        header(&p, &(tabs(&p, l, None) + &tools_bar(&p, &e, Some(&res), &profile_menu(&p, &app.profiles(), current.as_deref(), l), l)), &prefs),
        aside_with(&top, &p, &res, l),
        footer(l)
    );
    page(&format!("{q} · Scandaglio"), &prefs, &body, &format!("{place_script}{}", super::layout::LOOK_SCRIPT)).into_response()
}

pub(crate) async fn similar_page(e: Arc<Engine>, prefs: Prefs, p: Params, id: u64, profile: Option<Arc<crate::profiles::Active>>) -> Response {
    let l = prefs.l;
    let opts = options(&p, &prefs, profile);
    let e2 = e.clone();
    let found = match tokio::task::spawn_blocking(move || e2.similar(id, &opts)).await {
        Ok(Ok(r)) => r,
        Ok(Err(err)) => return error_page(&prefs, &err.to_string()),
        Err(err) => return error_page(&prefs, &err.to_string()),
    };
    let Some((title, res)) = found else {
        return error_page(&prefs, l.t("error.gone"));
    };
    let mut r = format!(r#"<p class="simhead">{}</p>"#, l.f("similar.head", &[("title", &esc(&title))]));
    r.push_str(&meta_line(&res, l));
    if res.hits.is_empty() {
        r.push_str(&format!(r#"<div class="empty"><p>{}</p></div>"#, l.t("similar.none")));
    }
    r.push_str(&result_list(&p, &prefs, &res));
    r.push_str(&pager(&res, &move |n| format!("/search?simili={id}&p={n}"), l));
    let body = format!(
        r#"{}<div class="wrap layout"><main class="res">{r}</main></div>{}"#,
        simple_header(l),
        footer(l)
    );
    let t = l.f("similar.title", &[("title", &title)]);
    page(&format!("{t} · Scandaglio"), &prefs, &body, "").into_response()
}
