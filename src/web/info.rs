// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Public index statistics and search help.

use super::layout::{footer, page, simple_header, title};
use super::prefs::Prefs;
use super::util::{capitalize, enc, esc, fmt_int_l, lang_label, lang_name_l};
use super::state::AppState;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Html;
use std::sync::Arc;

// ---------------------------------------------------------------- statistics and help

pub(crate) async fn stats(State(app): State<Arc<AppState>>, headers: HeaderMap) -> Html<String> {
    let e = app.engine();
    let prefs = Prefs::from_headers(&headers);
    let l = prefs.l;
    let s0 = e.stats();
    // In offline mode the statistics cover only the package pages.
    let offline_mode = super::offline::mode();
    let s = if offline_mode {
        crate::search::Stats { docs: s0.offline.docs, hosts: s0.offline.hosts, langs: s0.offline.langs.clone(), vocabulary: s0.vocabulary, dated: s0.offline.dated, offline: s0.offline.clone() }
    } else {
        s0.clone()
    };
    let max = s.langs.first().map(|(_, n)| *n).unwrap_or(1).max(1) as f64;
    let mut bars = String::new();
    for (i, (c, n)) in s.langs.iter().enumerate().take(40) {
        let name = if c.is_empty() { l.t("stats.unknown").to_string() } else { lang_label(c, l) };
        let pct = (*n as f64 / max * 100.0).max(0.6);
        let link = if c.is_empty() { esc(&name) } else { format!(r#"<a href="/search?q=lang:{}">{}</a>"#, enc(c), esc(&name)) };
        bars.push_str(&format!(
            r#"<div>{link}</div><div class="bar{}" style="width:{pct:.1}%"></div><div class="n">{}</div>"#,
            if i == 0 { " lead" } else { "" },
            fmt_int_l(*n as u64, l)
        ));
    }
    let rest = s.langs.len().saturating_sub(40);
    let rest_note = if rest > 0 { format!("<p>{}</p>", l.f("stats.rest", &[("n", &rest)])) } else { String::new() };
    let lead = s
        .langs
        .first()
        .map(|(c, n)| {
            let share = format!("{:.0}", *n as f64 / s.docs.max(1) as f64 * 100.0);
            l.f("stats.lead", &[("lang", &capitalize(&lang_name_l(c, l))), ("pct", &share)])
        })
        .unwrap_or_default();
    let nlangs = s.langs.iter().filter(|(c, _)| !c.is_empty()).count();
    let heading = l.f("stats.heading", &[("pages", &fmt_int_l(s.docs, l)), ("langs", &nlangs)]);
    let fig = |v: u64, key: &str| format!("<div><b>{}</b><span>{}</span></div>", fmt_int_l(v, l), l.t(key));
    // Pages of the offline packages (Kiwix), already counted among the indexed ones.
    let n_off = super::offline::pages(&app.data).min(s.docs);
    let offline = if n_off > 0 && !offline_mode {
        format!(r#"<div><b>{}</b><span><a href="/help#offline">{}</a></span></div>"#, fmt_int_l(n_off, l), esc(l.t("stats.offline")))
    } else {
        String::new()
    };
    let body = format!(
        r#"{}<div class="wrap doc"><h1>{heading}</h1>
<div class="figs">{}{offline}{}{}{}</div>
<h2>{}</h2><div class="bars">{bars}</div>{rest_note}</div>{}"#,
        simple_header(l),
        fig(s.docs, "stats.indexed"),
        fig(s.hosts as u64, "stats.sites"),
        fig(s.dated, "stats.dated"),
        fig(s.vocabulary as u64, "stats.vocabulary"),
        l.f("stats.by_lang", &[("lead", &esc(&lead))]),
        footer(l)
    );
    page(&title(l, "stats.title"), &prefs, &body, "")
}

/// Rows of the operators guide: keys help.rN.q (the query) and help.rN.d.
const HELP_ROWS: usize = 18;

/// Help paragraphs, in order: (heading key, or "" if it continues the previous one; key of the HTML text).
const HELP_PARAS: [(&str, &str); 12] = [
    ("help.tools", "help.tools_p1"),
    ("", "help.tools_p2"),
    ("help.tabs", "help.tabs_p"),
    ("help.ranking", "help.ranking_p"),
    ("help.languages", "help.languages_p"),
    // «Read offline»: the copies of Kiwix packages; the button in the results links here through its tooltip.
    ("help.offline", "help.offline_p"),
    // Privacy: the «No tracking» note at the bottom of the pages links here.
    ("help.privacy", "help.privacy_p1"),
    ("", "help.privacy_p2"),
    ("", "help.privacy_p3"),
    ("", "help.privacy_p4"),
    ("", "help.privacy_p5"),
    ("", "help.privacy_p6"),
];

pub(crate) async fn help(State(app): State<Arc<AppState>>, headers: HeaderMap) -> Html<String> {
    let prefs = Prefs::from_headers(&headers);
    let l = prefs.l;
    // «!bang» shortcuts in use, from the administration's list.
    let mut bangs = String::new();
    if crate::config::current().search.bangs {
        let list = app.bangs_list();
        if !list.is_empty() {
            let items: String = list.iter().map(|b| format!(r#"<dt><code>!{}</code></dt><dd>{}</dd>"#, esc(&b.key), esc(&b.name))).collect();
            bangs = format!(r#"<h2>{}</h2><p>{}</p><dl class="ops">{items}</dl>"#, l.t("help.bangs_title"), l.t("help.bangs_intro"));
        }
    }
    let mut dl = String::new();
    for i in 1..=HELP_ROWS {
        let (q, d) = (l.t(&format!("help.r{i}.q")), l.t(&format!("help.r{i}.d")));
        dl.push_str(&format!(r#"<dt><a href="/search?q={}">{}</a></dt><dd>{}</dd>"#, enc(q), esc(q), esc(d)));
    }
    let mut paras = String::new();
    for (h, p) in HELP_PARAS {
        if !h.is_empty() {
            let id = h.strip_prefix("help.").unwrap_or(h);
            paras.push_str(&format!("\n<h2 id=\"{id}\">{}</h2>", l.t(h)));
        }
        paras.push_str(&format!("\n<p>{}</p>", l.t(p)));
    }
    let body = format!(
        r#"{}<div class="wrap doc"><h1>{}</h1><dl class="ops">{dl}</dl>{bangs}{paras}
</div>{}"#,
        simple_header(l),
        l.t("nav.help"),
        footer(l)
    );
    page(&title(l, "nav.help"), &prefs, &body, "")
}
