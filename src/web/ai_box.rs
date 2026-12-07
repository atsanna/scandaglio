// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Riquadro della panoramica AI nella pagina dei risultati: testo che compare
//! man mano, fonti (a destra su schermi larghi, sotto il testo su quelli
//! stretti), "Mostra di più", copia, voto e la casella per le domande successive.

use super::util::{esc, monogram};
use crate::i18n::L;

/// Una fonte mostrata accanto alla risposta.
#[derive(Clone)]
pub(crate) struct Card {
    pub title: String,
    pub url: String,
    pub site: String,
    pub snippet: String,
    /// Miniatura servita dal nostro server (/img?…), se la pagina ha un'immagine.
    pub thumb: Option<String>,
}

/// Fonti visibili prima di "Mostra tutto".
const VISIBLE: usize = 3;

/// Schede delle fonti, numerate come le citazioni della risposta.
pub(crate) fn source_cards(cards: &[Card], l: L) -> String {
    let mut h = String::from(r#"<div class="srcs">"#);
    for (i, c) in cards.iter().enumerate() {
        let thumb = c.thumb.as_ref().map(|t| format!(r#"<img src="{}" alt="" loading="lazy" onerror="this.remove()">"#, esc(t))).unwrap_or_default();
        // Fonte di un pacchetto Kiwix col file tenuto: «Leggi offline» sotto la scheda.
        let offline = super::offline::pill(&c.url).map(|u| format!(r#"<a class="src-off" href="{}" title="{}">{}</a>"#, esc(&u), esc(l.t("results.offline_title")), l.t("results.offline"))).unwrap_or_default();
        h.push_str(&format!(
            r#"<div class="srcw{}"><a class="src" href="{}" rel="noopener"><span class="src-t"><span class="src-site">{}{}</span><b>{}</b><span class="src-s">{}</span></span>{thumb}</a>{offline}</div>"#,
            if i >= VISIBLE { " more" } else { "" },
            esc(&super::offline::target(&c.url)),
            monogram(&c.site),
            esc(&c.site),
            esc(&c.title),
            esc(&c.snippet)
        ));
    }
    if cards.len() > VISIBLE {
        h.push_str(&format!(r#"<button type="button" class="src-all" onclick="this.parentNode.classList.add('all');this.remove()">{}</button>"#, l.t("ai.show_all")));
    }
    h.push_str("</div>");
    h
}

/// Riquadro delle fonti in testa alla colonna laterale, riempito dallo script.
pub(crate) fn sources_slot(l: L) -> String {
    if !crate::config::current().ai.enabled {
        return String::new();
    }
    format!(r#"<section class="panel aio-side" id="aisrc" hidden><h2>{}</h2><div class="aio-src"></div></section>"#, l.t("ai.sources"))
}

pub(crate) const SPARK: &str = r#"<svg class="spark" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 2c.6 4.8 2.7 8.4 10 10-7.3 1.6-9.4 5.2-10 10-.6-4.8-2.7-8.4-10-10 7.3-1.6 9.4-5.2 10-10z"/></svg>"#;
const ICON_COPY: &str = r#"<svg viewBox="0 0 24 24" aria-hidden="true"><rect x="8" y="8" width="12" height="12" rx="2"/><path d="M16 8V6a2 2 0 0 0-2-2H6a2 2 0 0 0-2 2v8a2 2 0 0 0 2 2h2"/></svg>"#;
const ICON_UP: &str = r#"<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M7 22V11M2 13v7a2 2 0 0 0 2 2h12.3a2 2 0 0 0 2-1.7l1.4-8A2 2 0 0 0 17.7 10H14V5a3 3 0 0 0-3-3l-4 9"/></svg>"#;
const ICON_DOWN: &str = r#"<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M17 2v11M22 11V4a2 2 0 0 0-2-2H7.7a2 2 0 0 0-2 1.7l-1.4 8A2 2 0 0 0 6.3 14H10v5a3 3 0 0 0 3 3l4-9"/></svg>"#;
pub(crate) const ICON_SEND: &str = r#"<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M5 12h14M13 6l6 6-6 6"/></svg>"#;
const SCRIPT: &str = include_str!("ai_box.js");

/// Il riquadro; vuoto se l'AI è spenta. `profile` è il profilo di ordinamento
/// dei risultati: le fonti della risposta si cercano con lo stesso.
pub(crate) fn ai_box(q: &str, profile: Option<&str>, l: L) -> String {
    let conf = crate::config::current();
    let ai = &conf.ai;
    if !ai.enabled {
        return String::new();
    }
    let who = if ai.provider == "anthropic" { "Claude".to_string() } else { ai.model.clone() };
    let t = serde_json::json!({ "copied": l.t("ai.copied"), "more": l.t("ai.more"), "less": l.t("ai.less") }).to_string();
    let load = r#"<div class="aio-load" aria-hidden="true"><i></i><i></i><i></i></div>"#;
    format!(
        r#"<section class="aio" id="aibox" data-q="{q}" data-pr="{pr}" data-t="{t}" aria-live="polite">
<div class="aio-h">{SPARK}<span>{overview}</span></div>
<div class="aio-text clip">{load}</div><button type="button" class="aio-more" aria-expanded="false" hidden>{more}</button>
<div class="aio-src-inline"></div><div class="aio-thread"></div>
<div class="aio-foot"><span class="aio-disc">{note}</span><span class="aio-acts"><button type="button" data-a="copy" title="{copy}">{ICON_COPY}</button><button type="button" data-a="up" title="{good}">{ICON_UP}</button><button type="button" data-a="down" title="{bad}">{ICON_DOWN}</button></span><span class="aio-thanks" hidden>{thanks}</span></div>
<form class="aio-ask"><input name="q" type="text" placeholder="{ask}" aria-label="{ask}" autocomplete="off" maxlength="300"><button type="submit" aria-label="{send}">{ICON_SEND}</button></form>
</section><script>{SCRIPT}</script>"#,
        q = esc(q),
        pr = esc(profile.unwrap_or(crate::profiles::NONE)),
        t = esc(&t),
        overview = l.t("ai.overview"),
        more = l.t("ai.more"),
        note = esc(&l.f("ai.note", &[("who", &who)])),
        copy = l.t("ai.copy"),
        good = l.t("ai.good"),
        bad = l.t("ai.bad"),
        thanks = l.t("ai.thanks"),
        ask = l.t("ai.ask"),
        send = l.t("ai.send"),
    )
}
