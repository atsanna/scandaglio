// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Schede Tutti · Immagini · Notizie · Video e griglia delle immagini.

use super::params::Params;
use super::util::esc;
use crate::i18n::L;
use crate::search::Results;

/// (scheda, chiave del catalogo con il nome).
const TABS: [(Option<&str>, &str); 4] = [(None, "tabs.all"), (Some("img"), "tabs.images"), (Some("news"), "tabs.news"), (Some("video"), "tabs.video")];

/// Riga delle schede sotto la casella di ricerca.
/// `special` indica una scheda con pagina propria (per ora "maps").
pub(crate) fn tabs(p: &Params, l: L, special: Option<&str>) -> String {
    let cur = if special.is_some() { Some("-") } else { p.tab() };
    let mut h = format!(r#"<nav class="tabs" aria-label="{}">"#, esc(l.t("tabs.label")));
    // Modalità AI per prima, come nei motori noti, se l'AI è attiva.
    if crate::config::current().ai.enabled {
        let label = l.t("tabs.ai_mode");
        if special == Some("ai") {
            h.push_str(&format!(r#"<span class="on" aria-current="page">{label}</span>"#));
        } else {
            let pr = p.pr().map(|k| format!("&pr={}", super::util::enc(if k.is_empty() { crate::profiles::NONE } else { k }))).unwrap_or_default();
            h.push_str(&format!(r#"<a href="{}">{label}</a>"#, esc(&format!("/modalita-ai?q={}{pr}", super::util::enc(&p.q())))));
        }
    }
    for (tab, key) in TABS {
        let label = l.t(key);
        if tab == cur {
            h.push_str(&format!(r#"<span class="on" aria-current="page">{label}</span>"#));
        } else {
            h.push_str(&format!(r#"<a href="{}">{label}</a>"#, esc(&p.tab_url(tab))));
        }
    }
    if crate::config::current().maps.enabled {
        let label = l.t("tabs.maps");
        if special == Some("maps") {
            h.push_str(&format!(r#"<span class="on" aria-current="page">{label}</span>"#));
        } else {
            h.push_str(&format!(r#"<a href="/mappe?q={}">{label}</a>"#, super::util::enc(&p.q())));
        }
    }
    h.push_str("</nav>");
    h
}

/// Griglia della scheda Immagini.
pub(crate) fn image_grid(res: &Results, target: &str) -> String {
    if res.images.is_empty() {
        return String::new();
    }
    let mut h = String::from(r#"<div class="imgrid">"#);
    for i in &res.images {
        h.push_str(&format!(
            r#"<a class="im" href="{}"{target} title="{}"><img src="/img?d={}&amp;k={}" alt="{}" loading="lazy" onerror="this.closest('.im').remove()"><span class="cap">{}</span><span class="src">{}</span></a>"#,
            esc(&super::offline::target(&i.page_url)),
            esc(&i.page_title),
            i.doc,
            esc(&i.k),
            esc(&i.alt),
            esc(&i.alt),
            esc(i.host.trim_start_matches("www."))
        ));
    }
    h.push_str("</div>");
    h
}
