// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Modalità AI: una conversazione a pagina intera. Ogni domanda cerca nell'indice
//! (con la prima domanda come contesto) e il modello risponde citando le fonti;
//! le domande successive portano con sé gli ultimi turni. Stessi flussi della
//! panoramica AI (/ai), stessa protezione dai costi (ai.max_per_minute).

use super::ai_box::{ICON_SEND, SPARK};
use super::layout::{brand, page, title};
use super::params::Params;
use super::prefs::Prefs;
use super::util::esc;
use axum::extract::Query;
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Response};

const SCRIPT: &str = include_str!("ai_mode.js");

pub(crate) async fn ai_mode(headers: HeaderMap, Query(p): Query<Params>) -> Response {
    let prefs = Prefs::from_headers(&headers);
    let l = prefs.l;
    let conf = crate::config::current();
    if !conf.ai.enabled {
        return super::layout::error_page(&prefs, l.t("ai.off"));
    }
    let who = if conf.ai.provider == "anthropic" { "Claude".to_string() } else { conf.ai.model.clone() };
    let t = serde_json::json!({ "error": l.t("ai.unavailable"), "sources": l.t("ai.sources") }).to_string();
    let body = format!(
        r#"<div class="aim">
<header class="aim-top">{brand}{tabs}</header>
<main class="aim-main" id="aim" data-q="{q}" data-pr="{pr}" data-t="{t}" aria-live="polite">
<div class="aim-intro"><div class="aim-h">{SPARK}<span>{title}</span></div><p>{intro}</p></div>
<div class="aim-thread"></div>
</main>
<div class="aim-bar"><form class="aio-ask aim-ask"><input name="q" type="text" placeholder="{ask}" aria-label="{ask}" autocomplete="off" maxlength="300"><button type="submit" aria-label="{send}">{ICON_SEND}</button></form>
<p class="aim-note"><button type="button" class="aim-new">{new}</button> · {note}</p></div>
</div>"#,
        brand = brand(l),
        tabs = super::verticals::tabs(&p, l, Some("ai")),
        q = esc(&p.q()),
        pr = esc(p.pr().map(|k| if k.is_empty() { crate::profiles::NONE } else { k }).unwrap_or("")),
        t = esc(&t),
        title = l.t("ai_mode.title"),
        intro = l.t("ai_mode.intro"),
        ask = l.t("ai.ask"),
        send = l.t("ai.send"),
        new = l.t("ai_mode.new"),
        note = esc(&l.f("ai.note", &[("who", &who)])),
    );
    page(&title(l, "ai_mode.title"), &prefs, &body, &format!("<script>{{{SCRIPT}}}</script>")).into_response()
}
