// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Layout of the administration pages and checks on change requests.

use super::ui::{self, Ui};
use super::AdminState;
use crate::i18n::L;
use crate::web::esc;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};

pub(crate) const PUBLIC_CSS: &str = include_str!("../web/style.css");
pub(crate) const ADMIN_CSS: &str = include_str!("admin.css");

/// Sidebar entries: path and title key.
const NAV: [(&str, &str); 10] = [
    ("/", "admin.nav.overview"),
    ("/sites", "admin.nav.sites"),
    ("/weights", "admin.nav.boosts"),
    ("/suggestions", "admin.nav.suggestions"),
    ("/cleanup", "admin.nav.cleanup"),
    ("/bangs", "admin.nav.bangs"),
    ("/profiles", "admin.nav.profiles"),
    ("/jobs", "admin.nav.jobs"),
    ("/evaluation", "admin.nav.assess"),
    ("/config", "admin.nav.config"),
];

/// Full page: sidebar, title, content. `refresh` reloads every N seconds.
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
        // "Log out", only when a password is set.
        logout = if super::auth::stored(&crate::config::current().data).is_some() {
            format!(r#"<form method="post" action="/logout" class="logout"><button class="btn small" type="submit">{}</button></form>"#, esc(l.t("admin.auth.logout")))
        } else {
            String::new()
        },
    ))
}

/// Hidden field with the token, to put in every form that changes something.
pub fn token_field(state: &AdminState) -> String {
    format!(r#"<input type="hidden" name="t" value="{}">"#, state.token)
}

/// The request comes from a page of this site: the browser says so (Sec-Fetch-Site),
/// or Origin (or else Referer) names the same host. `Origin: null` is not enough.
pub fn same_origin(headers: &HeaderMap) -> bool {
    let get = |h| headers.get(h).and_then(|v: &axum::http::HeaderValue| v.to_str().ok());
    if let Some(site) = get(header::HeaderName::from_static("sec-fetch-site")) {
        return site == "same-origin";
    }
    let host = get(header::HOST).unwrap_or("");
    let origin = match get(header::ORIGIN) {
        Some(o) if o != "null" => o,
        _ => get(header::REFERER).unwrap_or(""),
    };
    !host.is_empty() && origin.split("://").nth(1).and_then(|r| r.split('/').next()) == Some(host)
}

/// Accepts the change only if the token is right and the request comes from this page.
pub fn check_post(state: &AdminState, headers: &HeaderMap, token: &str) -> Result<(), Response> {
    if token != state.token || !same_origin(headers) {
        let l = Ui::from(headers).l;
        return Err((StatusCode::FORBIDDEN, l.t("admin.shell.rejected")).into_response());
    }
    Ok(())
}

/// Outcome message at the top of the page (?ok=… or ?err=…).
pub fn flash(l: L, ok: Option<&str>, err: Option<&str>) -> String {
    match (ok, err) {
        (_, Some(e)) => format!(r#"<p class="flash err" role="alert">{}</p>"#, esc(&ui::message_text(l, e))),
        (Some(o), _) => format!(r#"<p class="flash ok" role="status">{}</p>"#, esc(&ui::message_text(l, o))),
        _ => String::new(),
    }
}

/// Horizontal bar with a value, for row charts.
pub fn bar_row(l: L, label: &str, value: u64, max: u64, lead: bool) -> String {
    let pct = if max == 0 { 0.0 } else { (value as f64 / max as f64 * 100.0).max(0.5) };
    format!(
        r#"<div class="bl">{}</div><div class="bt"><div class="bar{}" style="width:{pct:.1}%"></div></div><div class="bn">{}</div>"#,
        label,
        if lead { " lead" } else { "" },
        super::format::int(value, l)
    )
}

/// Error of a background job, shown in place of the page.
pub fn task_error(l: L, e: impl std::fmt::Display) -> String {
    format!("<p>{}</p>", esc(&l.f("admin.shell.error", &[("e", &e)])))
}

#[cfg(test)]
mod origin_tests {
    use super::*;

    fn h(pairs: &[(&'static str, &str)]) -> HeaderMap {
        let mut m = HeaderMap::new();
        for (k, v) in pairs {
            m.insert(*k, v.parse().unwrap());
        }
        m
    }

    #[test]
    fn same_origin_check() {
        assert!(same_origin(&h(&[("sec-fetch-site", "same-origin"), ("origin", "null")])));
        assert!(!same_origin(&h(&[("sec-fetch-site", "cross-site"), ("host", "a.it"), ("origin", "https://a.it")])));
        assert!(same_origin(&h(&[("host", "a.it"), ("origin", "https://a.it")])));
        assert!(same_origin(&h(&[("host", "a.it"), ("origin", "null"), ("referer", "https://a.it/admin/login")])));
        assert!(!same_origin(&h(&[("host", "a.it"), ("origin", "null")])));
        assert!(!same_origin(&h(&[("host", "a.it"), ("origin", "https://evil.example")])));
        assert!(!same_origin(&h(&[("origin", "https://a.it")])));
    }
}
