// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Barra Strumenti (periodo, lingua, alla lettera, profilo) e pannello Affina.

use super::layout::more_menu;
use super::params::{Params, PERIODS};
use super::util::{esc, fmt_int_l, lang_label};
use crate::i18n::L;
use crate::search::{Engine, Results};

/// Classe "on" per la voce scelta di un menu.
fn on(sel: bool) -> &'static str {
    if sel { r#" class="on""# } else { "" }
}

/// Menu del periodo di pubblicazione.
fn period_menu(p: &Params, e: &Engine, l: L) -> String {
    let (q, t, lr, v) = (p.q(), p.t(), p.lr(), p.verbatim());
    let any = l.t("tools.any_time");
    let cur = PERIODS.iter().find(|(k, _, _)| Some(*k) == t).map(|(_, key, _)| l.t(key)).unwrap_or(any);
    let s = e.stats();
    let mut h = format!(
        r#"<details class="dd{}"><summary>{cur}</summary><div class="menu"><a{} href="{}">{any}</a>"#,
        if t.is_some() { " on" } else { "" },
        on(t.is_none()),
        esc(&p.url(&q, None, lr, v))
    );
    for (k, key, _) in PERIODS {
        h.push_str(&format!(r#"<a{} href="{}">{}</a>"#, on(Some(k) == t), esc(&p.url(&q, Some(k), lr, v)), l.t(key)));
    }
    let note = l.f("tools.dated_note", &[("dated", &fmt_int_l(s.dated, l)), ("total", &fmt_int_l(s.docs, l))]);
    h.push_str(&format!("<p>{note}</p></div></details>"));
    h
}

/// Menu della lingua dei risultati.
fn lang_menu(p: &Params, e: &Engine, res: Option<&Results>, l: L) -> String {
    let (q, t, lr, v) = (p.q(), p.t(), p.lr(), p.verbatim());
    let any = l.t("tools.any_lang");
    let cur = lr.map(|c| lang_label(c, l)).unwrap_or_else(|| any.into());
    let mut h = format!(
        r#"<details class="dd{}"><summary>{}</summary><div class="menu"><a{} href="{}">{any}</a>"#,
        if lr.is_some() { " on" } else { "" },
        esc(&cur),
        on(lr.is_none()),
        esc(&p.url(&q, t, None, v))
    );
    let mut langs: Vec<String> = res.map(|r| r.facet_langs.iter().map(|(c, _)| c.clone()).collect()).unwrap_or_default();
    for (c, _) in e.stats().langs.iter().take(10) {
        if !c.is_empty() && !langs.contains(c) {
            langs.push(c.clone());
        }
    }
    if let Some(c) = lr {
        if !langs.iter().any(|x| x == c) {
            langs.insert(0, c.to_string());
        }
    }
    for c in langs.iter().take(12) {
        h.push_str(&format!(r#"<a{} href="{}">{}</a>"#, on(Some(c.as_str()) == lr), esc(&p.url(&q, t, Some(c), v)), esc(&lang_label(c, l))));
    }
    h.push_str("</div></details>");
    h
}

/// Barra Strumenti: periodo, lingua, alla lettera e il menu dei profili già pronto.
pub(crate) fn tools_bar(p: &Params, e: &Engine, res: Option<&Results>, profiles: &str, l: L) -> String {
    let (q, t, lr, v) = (p.q(), p.t(), p.lr(), p.verbatim());
    let mut h = format!(r#"<nav class="tools" aria-label="{}">"#, esc(l.t("tools.label")));
    h.push_str(&period_menu(p, e, l));
    h.push_str(&lang_menu(p, e, res, l));
    let (all, verb) = (l.t("tools.all_results"), l.t("tools.verbatim"));
    h.push_str(&format!(
        r#"<details class="dd{}"><summary>{}</summary><div class="menu"><a{} href="{}">{all}</a><a{} href="{}">{verb}</a><p>{}</p></div></details>"#,
        if v { " on" } else { "" },
        if v { verb } else { all },
        on(!v),
        esc(&p.url(&q, t, lr, false)),
        on(v),
        esc(&p.url(&q, t, lr, true)),
        l.t("tools.verbatim_note")
    ));
    h.push_str(profiles);
    if t.is_some() || lr.is_some() || v {
        h.push_str(&format!(r#"<a class="clear" href="{}">{}</a>"#, esc(&p.url(&q, None, None, false)), l.t("tools.clear")));
    }
    h.push_str(&more_menu(l));
    h.push_str("</nav>");
    h
}

/// Sostituisce (o aggiunge) un operatore `chiave:valore` nella query.
pub(crate) fn with_operator(q: &str, key: &str, value: &str) -> String {
    let prefix = format!("{key}:");
    let mut parts: Vec<&str> = q.split_whitespace().filter(|t| !t.starts_with(&prefix)).collect();
    let op = format!("{prefix}{value}");
    parts.push(&op);
    parts.join(" ")
}

pub(crate) fn without_operator(q: &str, key: &str) -> String {
    let prefix = format!("{key}:");
    q.split_whitespace().filter(|t| !t.starts_with(&prefix)).collect::<Vec<_>>().join(" ")
}

pub(crate) fn current_operator(q: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}:");
    q.split_whitespace().find_map(|t| t.strip_prefix(&prefix).map(|v| v.to_lowercase()))
}

pub(crate) fn facets_panel(p: &Params, res: &Results, l: L) -> String {
    let q = p.q();
    let langs_shown = res.facet_langs.len() >= 2 && p.lr().is_none();
    let sites_shown = res.facet_sites.len() >= 2 || current_operator(&q, "site").is_some();
    if !langs_shown && !sites_shown {
        return String::new();
    }
    let mut h = format!(r#"<div class="panel"><h2>{}</h2>"#, l.t("facets.refine"));
    if langs_shown {
        h.push_str(&format!(r#"<h3>{}</h3><div class="facet">"#, l.t("facets.language")));
        for (c, n) in &res.facet_langs {
            h.push_str(&format!(
                r#"<a href="{}">{}</a><span>{n}</span>"#,
                esc(&p.url(&q, p.t(), Some(c), p.verbatim())),
                esc(&lang_label(c, l))
            ));
        }
        h.push_str("</div>");
    }
    if sites_shown {
        let cur = current_operator(&q, "site");
        h.push_str(&format!(r#"<h3>{}</h3><div class="facet">"#, l.t("facets.site")));
        if cur.is_some() {
            h.push_str(&format!(r#"<a href="{}">{}</a><span></span>"#, esc(&p.same(&without_operator(&q, "site"))), l.t("facets.all_sites")));
        }
        for (s, n) in &res.facet_sites {
            h.push_str(&format!(
                r#"<a{} href="{}">{}</a><span>{n}</span>"#,
                on(cur.as_deref() == Some(s.as_str())),
                esc(&p.same(&with_operator(&q, "site", s))),
                esc(s.trim_start_matches("www."))
            ));
        }
        h.push_str("</div>");
    }
    h.push_str("</div>");
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::web::util::{esc, fmt_int};

    #[test]
    fn operatori() {
        assert_eq!(with_operator("gatto lang:en", "lang", "it"), "gatto lang:it");
        assert_eq!(without_operator("gatto site:x.it", "site"), "gatto");
        assert_eq!(fmt_int(1234567), "1.234.567");
        assert_eq!(esc("<a href=\"x\">"), "&lt;a href=&quot;x&quot;&gt;");
    }
}
