// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Administration language: chosen per request (cookie, then browser),
//! selector in the sidebar, outcome messages as catalog keys.

use crate::i18n::{self, L};
use crate::web::esc;
use axum::extract::Query;
use axum::http::{header, HeaderMap};
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;

/// Cookie with the chosen language; absent = the browser's.
const COOKIE: &str = "scandaglio_admin_ui";

/// Language of a request and saved preference (for the selector).
#[derive(Clone, Copy)]
pub struct Ui {
    pub l: L,
    pub pref: Option<&'static str>,
}

impl Ui {
    pub fn from(headers: &HeaderMap) -> Ui {
        let cookie = headers
            .get_all(header::COOKIE)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(';'))
            .find_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('=').map(str::trim));
        let pref = cookie.and_then(known);
        let accept = headers.get(header::ACCEPT_LANGUAGE).and_then(|v| v.to_str().ok());
        Ui { l: L::choose(pref, accept), pref }
    }
}

/// The code, if it is an available language.
fn known(code: &str) -> Option<&'static str> {
    i18n::available().into_iter().map(|(c, _)| c).find(|c| *c == code)
}

/// Language selector for the sidebar.
pub fn selector(ui: &Ui) -> String {
    let l = ui.l;
    let opt = |value: &str, label: &str, on: bool| {
        format!(r#"<option value="{value}"{}>{}</option>"#, if on { " selected" } else { "" }, esc(label))
    };
    // In automatic mode the resulting language is shown too.
    let auto = match ui.pref {
        None => format!("{} · {}", l.t("admin.shell.lang_auto"), l.name()),
        Some(_) => l.t("admin.shell.lang_auto").to_string(),
    };
    let mut opts = opt("", &auto, ui.pref.is_none());
    for (code, name) in i18n::available() {
        opts.push_str(&opt(code, name, ui.pref == Some(code)));
    }
    format!(
        r#"<form class="langsel" method="get" action="/lang"><label for="ui-lang">{}</label><select id="ui-lang" name="l" onchange="this.form.submit()">{opts}</select><noscript><button class="btn small" type="submit">{}</button></noscript></form>"#,
        l.t("admin.shell.lang_label"),
        l.t("admin.shell.lang_apply")
    )
}

#[derive(Deserialize)]
pub struct LangParams {
    l: Option<String>,
}

/// GET /lang?l=en: saves the choice in the cookie and goes back to the previous page.
pub async fn set_lang(headers: HeaderMap, Query(p): Query<LangParams>) -> Response {
    let cookie = match p.l.as_deref().and_then(known) {
        Some(code) => format!("{COOKIE}={code}; Path=/; Max-Age=31536000; SameSite=Strict; HttpOnly"),
        None => format!("{COOKIE}=; Path=/; Max-Age=0; SameSite=Strict; HttpOnly"),
    };
    let mut r = Redirect::to(&back(&headers)).into_response();
    if let Ok(v) = cookie.parse() {
        r.headers_mut().insert(header::SET_COOKIE, v);
    }
    r
}

/// Path of the referring page, if it belongs to this service; otherwise "/".
fn back(headers: &HeaderMap) -> String {
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    let referer = headers.get(header::REFERER).and_then(|v| v.to_str().ok()).unwrap_or("");
    let rest = referer.split_once("://").map(|(_, r)| r).unwrap_or("");
    match rest.split_once('/') {
        Some((h, path)) if !host.is_empty() && h == host && !path.starts_with('/') => format!("/{path}"),
        _ => "/".into(),
    }
}

/// Outcome message to pass in ?ok= or ?err=: key in `admin.msg` and values.
pub fn msg(key: &str, args: &[(&str, &str)]) -> String {
    if args.is_empty() {
        return key.to_string();
    }
    let mut s = url::form_urlencoded::Serializer::new(String::new());
    for (k, v) in args {
        s.append_pair(k, v);
    }
    format!("{key};{}", s.finish())
}

/// Redirect to `path` with the outcome: `kind` is "ok" or "err".
pub fn redirect(path: &str, kind: &str, message: &str) -> Response {
    let enc: String = url::form_urlencoded::byte_serialize(message.as_bytes()).collect();
    Redirect::to(&format!("{path}?{kind}={enc}")).into_response()
}

/// The text of a message: translated if it is a known key, otherwise as is.
pub fn message_text(l: L, m: &str) -> String {
    let (key, args) = m.split_once(';').unwrap_or((m, ""));
    let Some(text) = l.try_t(&format!("admin.msg.{key}")) else { return m.to_string() };
    let mut out = text.to_string();
    for (k, v) in url::form_urlencoded::parse(args.as_bytes()) {
        out = out.replace(&format!("{{{k}}}"), &v);
    }
    out
}

/// Name of a document language (ISO code) in the interface language.
pub fn lang_name(l: L, code: &str) -> String {
    match l.try_t(&format!("admin.langname.{code}")) {
        Some(n) => n.to_string(),
        None => crate::text::lang_name(code).to_string(),
    }
}

/// A value stored in Italian in the archives (status, source), translated if known.
pub fn stored(l: L, area: &str, value: &str) -> String {
    let key = value.trim().replace([' ', '-'], "_");
    l.try_t(&format!("admin.stored.{area}.{key}")).map(str::to_string).unwrap_or_else(|| value.to_string())
}

/// Reason for a removal (written by the crawler in Italian), translated if known.
pub fn removal_reason(l: L, r: &str) -> String {
    let num = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    let with = |key: &str, name: &str, v: String| l.f(&format!("admin.reason.{key}"), &[(name, &v)]);
    match r {
        "tolta a mano" => l.t("admin.reason.manual").into(),
        "sito irraggiungibile" => l.t("admin.reason.site_unreachable").into(),
        "vietata da robots.txt" => l.t("admin.reason.robots").into(),
        "chiede di non essere indicizzata" => l.t("admin.reason.noindex").into(),
        "non è più una pagina indicizzabile" => l.t("admin.reason.not_indexable").into(),
        crate::crawl::renew::REPLACED => l.t("admin.reason.replaced").into(),
        r if r.starts_with("non esiste più (") => with("gone", "code", num(r)),
        r if r.starts_with("irraggiungibile (") => with("unreachable", "n", num(r)),
        r if r.starts_with("risposta ") && !num(r).is_empty() => with("response", "code", num(r)),
        other => other.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_and_values() {
        let en = L::get("en");
        let it = L::get("it");
        let m = msg("boost_saved", &[("site", "a;b=c.it"), ("w", "2")]);
        assert_eq!(message_text(it, &m), "Peso di a;b=c.it salvato: 2");
        assert_eq!(message_text(en, "errore qualsiasi: x=1"), "errore qualsiasi: x=1");
        assert_eq!(removal_reason(it, "non esiste più (404)"), "non esiste più (404)");
        assert_eq!(removal_reason(en, "irraggiungibile (3 tentativi)"), "unreachable (3 attempts)");
        assert_eq!(stored(it, "run", "in corso"), "in corso");
        assert_eq!(stored(en, "run", "sconosciuto"), "sconosciuto");
        assert_eq!(lang_name(it, "de"), "tedesco");
    }

    #[test]
    fn back_only_internal() {
        let mut h = HeaderMap::new();
        h.insert(header::HOST, "127.0.0.1:8078".parse().unwrap());
        h.insert(header::REFERER, "http://127.0.0.1:8078/site?h=a.it".parse().unwrap());
        assert_eq!(back(&h), "/site?h=a.it");
        h.insert(header::REFERER, "http://altro.it/x".parse().unwrap());
        assert_eq!(back(&h), "/");
        h.insert(header::REFERER, "http://127.0.0.1:8078//altro.it".parse().unwrap());
        assert_eq!(back(&h), "/");
    }
}
