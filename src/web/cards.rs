// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Cards above and beside the results: instant answer, featured snippet,
//! knowledge panel.

use super::params::Params;
use super::tools::facets_panel;
use super::util::{esc, lang_label};
use crate::i18n::L;
use crate::search::Results;

/// Instant answer: calculation, conversion, time in a city. The engine computes
/// it in Italian; here it is rewritten in the interface language.
pub(crate) fn answer_card(res: &Results, l: L) -> String {
    let Some(a) = res.answer.as_ref().map(|a| crate::answers::answer_in(&res.query, l).unwrap_or_else(|| a.clone())) else {
        return String::new();
    };
    let detail = if a.detail.is_empty() { String::new() } else { format!(r#"<p class="ad">{}</p>"#, esc(&a.detail)) };
    format!(
        r#"<section class="answer" aria-label="{}"><p class="aq">{}</p><p class="ar">{}</p>{detail}</section>"#,
        esc(l.t("cards.answer")),
        esc(&a.question),
        esc(&a.result)
    )
}

/// The sentence from the top results that answers the question.
pub(crate) fn featured_card(res: &Results, l: L) -> String {
    let Some(f) = &res.featured else { return String::new() };
    format!(
        r#"<section class="featured" aria-label="{}"><p class="ft">{}</p><a class="fs" href="{}"><span class="host">{}</span><span class="ftitle">{}</span></a></section>"#,
        esc(l.t("cards.featured")),
        f.html,
        esc(&f.url),
        esc(f.host.trim_start_matches("www.")),
        esc(&f.title)
    )
}

/// Knowledge panel from Wikipedia.
fn knowledge_panel(res: &Results, l: L) -> String {
    let Some(p) = &res.panel else { return String::new() };
    let mut others = String::new();
    for (lang, url) in &p.others {
        others.push_str(&format!(r#"<a href="{}" title="{}">{}</a>"#, esc(url), esc(&lang_label(lang, l)), esc(lang)));
    }
    let others = if others.is_empty() { String::new() } else { format!(r#"<p class="kl">{} {others}</p>"#, l.t("cards.other_langs")) };
    format!(
        r#"<div class="kpanel" lang="{}"><h2>{}</h2><p>{}</p><p class="ksrc"><a href="{}">Wikipedia ({})</a></p>{others}</div>"#,
        esc(&p.lang),
        esc(&p.title),
        esc(&p.summary),
        esc(&p.url),
        esc(&p.lang)
    )
}

/// Right column: knowledge panel and Refine panel.
/// Side column with a box at the top (the sources of the AI overview).
pub(crate) fn aside_with(top: &str, p: &Params, res: &Results, l: L) -> String {
    let inner = top.to_string() + &knowledge_panel(res, l) + &facets_panel(p, res, l);
    if inner.is_empty() { String::new() } else { format!("<aside>{inner}</aside>") }
}
