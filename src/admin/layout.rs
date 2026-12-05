//! Struttura delle pagine di amministrazione e controlli sulle richieste di modifica.

use super::AdminState;
use crate::web::esc;
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};

const PUBLIC_CSS: &str = include_str!("../web/style.css");
const ADMIN_CSS: &str = include_str!("admin.css");

const NAV: [(&str, &str); 7] = [
    ("/", "Panoramica"),
    ("/siti", "Siti"),
    ("/pesi", "Pesi dei siti"),
    ("/segnalazioni", "Segnalazioni"),
    ("/pulizia", "Pulizia"),
    ("/lavori", "Crawl e indice"),
    ("/configurazione", "Configurazione"),
];

/// Pagina completa: barra laterale, titolo, contenuto. `refresh` ricarica ogni N secondi.
pub fn shell(title: &str, active: &str, body: &str, refresh: Option<u32>) -> Html<String> {
    let mut nav = String::new();
    for (href, label) in NAV {
        let cls = if href == active { r#" class="on" aria-current="page""# } else { "" };
        nav.push_str(&format!(r#"<a href="{href}"{cls}>{label}</a>"#));
    }
    let meta = refresh.map(|s| format!(r#"<meta http-equiv="refresh" content="{s}">"#)).unwrap_or_default();
    Html(format!(
        r#"<!DOCTYPE html><html lang="it"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="light dark">{meta}
<title>{} · Amministrazione Scandaglio</title><style>{PUBLIC_CSS}{ADMIN_CSS}</style></head>
<body class="admin"><aside class="side"><div class="brandline">Scandaglio<span>amministrazione</span></div><nav>{nav}</nav>
<p class="local">Servizio locale, non esposto.</p></aside><main class="main">{body}</main></body></html>"#,
        esc(title)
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
        return Err((StatusCode::FORBIDDEN, "richiesta rifiutata: ricarica la pagina e riprova").into_response());
    }
    Ok(())
}

/// Messaggio di esito in cima alla pagina (?ok=… o ?err=…).
pub fn flash(ok: Option<&str>, err: Option<&str>) -> String {
    match (ok, err) {
        (_, Some(e)) => format!(r#"<p class="flash err" role="alert">{}</p>"#, esc(e)),
        (Some(o), _) => format!(r#"<p class="flash ok" role="status">{}</p>"#, esc(o)),
        _ => String::new(),
    }
}

/// Barra orizzontale con valore, per i grafici a righe.
pub fn bar_row(label: &str, value: u64, max: u64, lead: bool) -> String {
    let pct = if max == 0 { 0.0 } else { (value as f64 / max as f64 * 100.0).max(0.5) };
    format!(
        r#"<div class="bl">{}</div><div class="bt"><div class="bar{}" style="width:{pct:.1}%"></div></div><div class="bn">{}</div>"#,
        label,
        if lead { " lead" } else { "" },
        crate::web::fmt_int(value)
    )
}

pub fn fmt_bytes(n: u64) -> String {
    let (v, u) = match n {
        n if n >= 1 << 30 => (n as f64 / (1u64 << 30) as f64, "GB"),
        n if n >= 1 << 20 => (n as f64 / (1u64 << 20) as f64, "MB"),
        n if n >= 1 << 10 => (n as f64 / 1024.0, "KB"),
        n => (n as f64, "B"),
    };
    format!("{v:.1} {u}").replace('.', ",")
}

/// Data e ora brevi: "5 dic 2026, 17:40".
pub fn fmt_time(ts: i64) -> String {
    use chrono::{Datelike, Timelike};
    const M: [&str; 12] = ["gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic"];
    match chrono::DateTime::from_timestamp(ts, 0).map(|d| d.with_timezone(&chrono::Local)) {
        Some(d) => format!("{} {} {}, {:02}:{:02}", d.day(), M[d.month0() as usize], d.year(), d.hour(), d.minute()),
        None => "—".into(),
    }
}

pub fn fmt_duration(secs: i64) -> String {
    match secs {
        s if s < 60 => format!("{s} s"),
        s if s < 3600 => format!("{} min {} s", s / 60, s % 60),
        s => format!("{} h {} min", s / 3600, (s % 3600) / 60),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formati() {
        assert_eq!(fmt_bytes(1536), "1,5 KB");
        assert_eq!(fmt_bytes(83 * 1024 * 1024), "83,0 MB");
        assert_eq!(fmt_duration(316), "5 min 16 s");
    }
}
