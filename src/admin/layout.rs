// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Struttura delle pagine di amministrazione e controlli sulle richieste di modifica.

use super::ui::{self, Ui};
use super::AdminState;
use crate::i18n::L;
use crate::web::esc;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};

pub(crate) const PUBLIC_CSS: &str = include_str!("../web/style.css");
pub(crate) const ADMIN_CSS: &str = include_str!("admin.css");

/// Voci della barra laterale: indirizzo e chiave del titolo.
const NAV: [(&str, &str); 10] = [
    ("/", "admin.nav.overview"),
    ("/siti", "admin.nav.sites"),
    ("/pesi", "admin.nav.boosts"),
    ("/segnalazioni", "admin.nav.suggestions"),
    ("/pulizia", "admin.nav.cleanup"),
    ("/scorciatoie", "admin.nav.bangs"),
    ("/profili", "admin.nav.profiles"),
    ("/lavori", "admin.nav.jobs"),
    ("/valutazione", "admin.nav.assess"),
    ("/configurazione", "admin.nav.config"),
];

/// Pagina completa: barra laterale, titolo, contenuto. `refresh` ricarica ogni N secondi.
pub fn shell(ui: &Ui, title: &str, active: &str, body: &str, refresh: Option<u32>) -> Html<String> {
    let l = ui.l;
    let mut nav = String::new();
    for (href, key) in NAV {
        let cls = if href == active { r#" class="on" aria-current="page""# } else { "" };
        nav.push_str(&format!(r#"<a href="{href}"{cls}>{}</a>"#, l.t(key)));
    }
    let meta = refresh.map(|s| format!(r#"<meta http-equiv="refresh" content="{s}">"#)).unwrap_or_default();
    Html(format!(
        r#"<!DOCTYPE html><html lang="{lang}"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="light dark">{meta}
<link rel="icon" type="image/svg+xml" href="/favicon.svg">
<title>{} · {}</title><style>{PUBLIC_CSS}{ADMIN_CSS}</style></head>
<body class="admin"><aside class="side"><div class="brandline"><span class="brand">{brand}Scandaglio</span><span>{}</span></div><nav>{nav}</nav>
<div class="foot">{}{logout}<p class="local">{}</p></div></aside><main class="main">{body}</main></body></html>"#,
        esc(title),
        l.t("admin.shell.title"),
        l.t("admin.shell.brand"),
        ui::selector(ui),
        l.t("admin.shell.local"),
        lang = l.code(),
        brand = crate::web::BRAND_SVG,
        // «Esci», solo con la password impostata.
        logout = if super::auth::stored(&crate::config::current().data).is_some() {
            format!(r#"<form method="post" action="/esci" class="logout"><button class="btn small" type="submit">{}</button></form>"#, esc(l.t("admin.auth.logout")))
        } else {
            String::new()
        },
    ))
}

/// Campo nascosto con il gettone, da mettere in ogni modulo che modifica qualcosa.
pub fn token_field(state: &AdminState) -> String {
    format!(r#"<input type="hidden" name="t" value="{}">"#, state.token)
}

/// Accetta la modifica solo se il gettone è giusto e la richiesta viene da questa pagina.
pub fn check_post(state: &AdminState, headers: &HeaderMap, token: &str) -> Result<(), Response> {
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    let origin = headers
        .get(header::ORIGIN)
        .or_else(|| headers.get(header::REFERER))
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let same_origin = origin.split("://").nth(1).and_then(|r| r.split('/').next()) == Some(host);
    if token != state.token || !same_origin {
        let l = Ui::from(headers).l;
        return Err((StatusCode::FORBIDDEN, l.t("admin.shell.rejected")).into_response());
    }
    Ok(())
}

/// Messaggio di esito in cima alla pagina (?ok=… o ?err=…).
pub fn flash(l: L, ok: Option<&str>, err: Option<&str>) -> String {
    match (ok, err) {
        (_, Some(e)) => format!(r#"<p class="flash err" role="alert">{}</p>"#, esc(&ui::message_text(l, e))),
        (Some(o), _) => format!(r#"<p class="flash ok" role="status">{}</p>"#, esc(&ui::message_text(l, o))),
        _ => String::new(),
    }
}

/// Barra orizzontale con valore, per i grafici a righe.
pub fn bar_row(l: L, label: &str, value: u64, max: u64, lead: bool) -> String {
    let pct = if max == 0 { 0.0 } else { (value as f64 / max as f64 * 100.0).max(0.5) };
    format!(
        r#"<div class="bl">{}</div><div class="bt"><div class="bar{}" style="width:{pct:.1}%"></div></div><div class="bn">{}</div>"#,
        label,
        if lead { " lead" } else { "" },
        super::format::int(value, l)
    )
}

/// Errore di un lavoro in background, mostrato al posto della pagina.
pub fn task_error(l: L, e: impl std::fmt::Display) -> String {
    format!("<p>{}</p>", esc(&l.f("admin.shell.error", &[("e", &e)])))
}
