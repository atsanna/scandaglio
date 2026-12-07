// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Pagina iniziale con la carta nautica.

use super::layout::{page, BRAND_SVG, GEAR_SVG};
use super::prefs::Prefs;
use super::util::{esc, fmt_int_l};
use super::state::AppState;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Html;
use std::sync::Arc;

/// Disegno della carta nautica (web/home.js): isobate, fondali, scandagli, sagola.
/// Effetti della home al posto della carta (web/home_fx.js), secondo data-fx.
const HOME_SCRIPT: &str = concat!("<script>{", include_str!("home.js"), "}{", include_str!("home_fx.js"), "}{", include_str!("home_look.js"), "}</script>");

/// La nota di ui.home_notice nella lingua `lang`: la riga «lang: …», altrimenti
/// quella senza codice, altrimenti l'inglese, altrimenti la prima.
fn notice_for(lines: &[String], lang: &str) -> Option<String> {
    let mut plain = None;
    let mut by_lang: Vec<(String, String)> = Vec::new();
    for raw in lines.iter().map(|l| l.trim()).filter(|l| !l.is_empty()) {
        match raw.split_once(':') {
            Some((code, text)) if (2..=3).contains(&code.trim().len()) && code.trim().chars().all(|c| c.is_ascii_alphabetic()) => {
                by_lang.push((code.trim().to_ascii_lowercase(), text.trim().to_string()))
            }
            _ => {
                plain.get_or_insert_with(|| raw.to_string());
            }
        }
    }
    let pick = |c: &str| by_lang.iter().find(|(k, _)| k == c).map(|(_, t)| t.clone());
    pick(lang).or(plain).or_else(|| pick("en")).or_else(|| by_lang.first().map(|(_, t)| t.clone())).filter(|t| !t.is_empty())
}

/// Pannellino «Aspetto» della home: effetto e tema, cambiati al volo.
fn look_panel(prefs: &Prefs) -> String {
    let l = prefs.l;
    let current = prefs.effect();
    let fx: String = super::prefs::EFFECTS
        .iter()
        .map(|v| {
            format!(
                r#"<label><b><input type="radio" name="lfx" value="{v}"{}> {}</b><span>{}</span></label>"#,
                if *v == current { " checked" } else { "" },
                esc(l.t(&format!("settings.fx_{v}"))),
                esc(l.t(&format!("settings.fx_{v}_d")))
            )
        })
        .collect();
    let th = prefs.theme.as_deref().unwrap_or("");
    // Lingua dell'interfaccia: automatica (dal browser) o una dei cataloghi, ciascuna col suo nome.
    let cur = prefs.ui.as_deref().unwrap_or("");
    let mut langs = format!(r#"<option value=""{}>{}</option>"#, if cur.is_empty() { " selected" } else { "" }, esc(l.t("settings.ui_auto")));
    for (code, name) in crate::i18n::available() {
        langs.push_str(&format!(r#"<option value="{c}" lang="{c}"{}>{}</option>"#, if code == cur { " selected" } else { "" }, esc(name), c = esc(code)));
    }
    let theme: String = [("", "settings.theme_system"), ("light", "settings.theme_light"), ("dark", "settings.theme_dark")]
        .iter()
        .map(|(v, k)| format!(r#"<label><input type="radio" name="lth" value="{v}"{}> {}</label>"#, if *v == th { " checked" } else { "" }, esc(l.t(k))))
        .collect();
    format!(
        r#"<div class="look" id="look" role="dialog" aria-label="{}" hidden><div class="lk-top"><h3>{}</h3><button class="lk-x" type="button" aria-label="×">×</button></div>
<p class="lk-h">{}</p><div class="lk-fx">{fx}</div><div class="lk-row"><div><p class="lk-h">{}</p><div class="lk-th">{theme}</div></div><div><p class="lk-h"><label for="lui">{}</label></p><select id="lui" name="lui">{langs}</select></div></div><p class="lk-more"><a href="/impostazioni">{}</a></p></div>"#,
        esc(l.t("home.look_title")),
        esc(l.t("home.look_title")),
        esc(l.t("home.look_fx")),
        esc(l.t("home.look_theme")),
        esc(l.t("settings.ui_lang")),
        esc(l.t("home.look_more")),
    )
}

/// Esempi di operatori: chiavi del catalogo home.opN.q (la ricerca) e home.opN.d (la spiegazione).
const OPS: [&str; 6] = ["op1", "op2", "op3", "op4", "op5", "op6"];

pub(crate) async fn home(State(app): State<Arc<AppState>>, headers: HeaderMap) -> Html<String> {
    let e = app.engine();
    let prefs = Prefs::from_headers(&headers);
    let l = prefs.l;
    let s = e.stats();
    // In modalità offline le cifre sono quelle delle sole pagine dei pacchetti.
    let offline_mode = super::offline::mode();
    let (docs, hosts, langs) = if offline_mode { (s.offline.docs, s.offline.hosts, &s.offline.langs) } else { (s.docs, s.hosts, &s.langs) };
    let label = l.f("home.depth", &[("n", &fmt_int_l(docs, l))]);
    let example_lang = prefs.lang.clone().or_else(|| langs.first().map(|(c, _)| c.clone())).unwrap_or_else(|| "it".into());
    // Le pagine dei pacchetti offline (Kiwix) sono nel totale: si dice quante sono.
    let n_off = super::offline::pages(&app.data);
    let offline = if offline_mode {
        format!(r#"<p class="figline">{} <a href="/aiuto#offline">{}</a></p>"#, esc(l.t("home.offline_mode")), esc(l.t("home.offline_link")))
    } else if n_off > 0 {
        format!(
            r#"<p class="figline">{}</p>"#,
            l.f("home.offline_note", &[("n", &fmt_int_l(n_off.min(s.docs), l)), ("link", &format!(r#"<a href="/aiuto#offline">{}</a>"#, esc(l.t("home.offline_link"))))])
        )
    } else {
        String::new()
    };
    // Effetto della home: quello delle impostazioni o quello del sito; per
    // «Ricerche» gli esempi di operatori nella lingua della pagina e righe
    // generiche del crawler (nessuna ricerca vera di qualcuno).
    let fx = prefs.effect();
    let mut words: Vec<String> = OPS.iter().map(|op| l.t(&format!("home.{op}.q")).to_string()).collect();
    words.push(format!("lang:{example_lang}"));
    words.extend(["robots.txt · crawl-delay 1s", "sitemap.xml", "GET / 200 OK", "!w", "filetype:pdf", "intitle:"].map(String::from));
    let words = serde_json::to_string(&words).unwrap_or_else(|_| "[]".into());
    let cfg = crate::config::current();
    // In alto: guida e ricerca avanzata a sinistra; mappe, modalità AI e impostazioni a destra.
    let mut right = String::new();
    if cfg.maps.enabled {
        right.push_str(&format!(r#"<a href="/mappe">{}</a>"#, esc(l.t("tabs.maps"))));
    }
    if cfg.ai.enabled {
        right.push_str(&format!(r#"<a href="/modalita-ai">{}</a>"#, esc(l.t("tabs.ai_mode"))));
    }
    let ai_chip = if cfg.ai.enabled {
        format!(
            r#"<a class="chip" href="/modalita-ai" title="{t}"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3l1.8 4.6L18 9.4l-4.2 1.8L12 16l-1.8-4.8L6 9.4l4.2-1.8z"/><path d="M19 15l.8 2 2 .8-2 .8-.8 2-.8-2-2-.8 2-.8z"/></svg><span>{t}</span></a>"#,
            t = esc(l.t("tabs.ai_mode"))
        )
    } else {
        String::new()
    };
    let ph = esc(l.t("layout.search_web"));
    // Nota di chi gestisce l'installazione (ui.home_notice), in fondo alla home,
    // nella lingua della pagina.
    let notice = match notice_for(&cfg.ui.home_notice, l.code()) {
        Some(n) => format!(r#"<p class="notice">{}</p>"#, esc(&n)),
        None => String::new(),
    };
    let nlangs = langs.iter().filter(|(c, _)| !c.is_empty()).count();
    let body = format!(
        r#"<div class="lite"><section class="sea" id="sea" data-fx="{}" data-words="{}"><svg id="chart" data-label="{}" aria-hidden="true"></svg>
<nav class="topnav" aria-label="{}"><a class="hide-s" href="/aiuto">{}</a><a class="hide-s" href="/avanzata">{}</a><span class="sp"></span>{right}<a class="gear" href="/impostazioni" title="{}" aria-label="{}">{GEAR_SVG}</a></nav>
<div class="hero"><span class="brand" role="heading" aria-level="1">{BRAND_SVG}Scandaglio</span>
<p class="tagline">{}</p>
<form action="/search" method="get" role="search"><div class="search"><svg class="mag" viewBox="0 0 24 24" aria-hidden="true"><circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5 21 21"/></svg><input id="q" name="q" type="search" aria-label="{ph}" placeholder="{ph}" autocomplete="off" spellcheck="false" enterkeyhint="search" autofocus>{ai_chip}</div>
<div class="btns"><button class="btn" type="submit">{}</button><button class="btn" type="submit" formaction="/fortunato">{}</button></div></form>
<p class="figline">{} {} · {} {} · {} {} · <a href="/stats">{}</a></p>{offline}</div>{notice}</section>
{}</div>{}"#,
        esc(&fx),
        esc(&words),
        esc(&label),
        esc(l.t("tabs.label")),
        esc(l.t("nav.help")),
        esc(l.t("nav.advanced")),
        esc(l.t("nav.settings")),
        esc(l.t("nav.settings")),
        l.t("home.tagline"),
        l.t("home.search_button"),
        l.t("home.lucky"),
        fmt_int_l(docs, l),
        l.t("home.pages"),
        fmt_int_l(hosts as u64, l),
        l.t("home.sites"),
        nlangs,
        l.t("home.languages"),
        esc(&l.t("home.full_stats").to_lowercase()),
        super::layout::footer_with(l, true),
        look_panel(&prefs),
    );
    page("Scandaglio", &prefs, &body, HOME_SCRIPT)
}

#[cfg(test)]
mod tests {
    #[test]
    fn nota_nella_lingua_della_pagina() {
        let l = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let n = l(&["it: Progetto personale.", "en: Personal project.", "Projet personnel (tous)."]);
        assert_eq!(super::notice_for(&n, "it").as_deref(), Some("Progetto personale."));
        assert_eq!(super::notice_for(&n, "en").as_deref(), Some("Personal project."));
        assert_eq!(super::notice_for(&n, "de").as_deref(), Some("Projet personnel (tous)."));
        let solo = l(&["it: Solo italiano.", "en: English only."]);
        assert_eq!(super::notice_for(&solo, "pt").as_deref(), Some("English only."));
        assert_eq!(super::notice_for(&l(&["Uguale per tutti: anche coi due punti."]), "fr").as_deref(), Some("Uguale per tutti: anche coi due punti."));
        assert_eq!(super::notice_for(&[], "it"), None);
    }
}
