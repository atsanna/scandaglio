// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Licenza e codice sorgente: la pagina /licenza (AGPL-3.0-or-later, dove
//! trovare il codice di questa installazione, dati e modelli di terzi) e il testo
//! completo della licenza in /licenza.txt. La sezione 13 dell'AGPL chiede di
//! offrire il codice sorgente a chi usa il servizio in rete: il link «Codice
//! sorgente» in fondo a ogni pagina porta a server.source_url o qui.

use super::layout::{footer, page, simple_header, title};
use super::prefs::Prefs;
use super::util::esc;
use axum::http::{header, HeaderMap};
use axum::response::{Html, IntoResponse, Response};

/// Il testo della licenza, lo stesso file LICENSE del codice sorgente.
const LICENSE_TEXT: &str = include_str!("../../LICENSE");

pub(crate) async fn page_license(headers: HeaderMap) -> Html<String> {
    let prefs = Prefs::from_headers(&headers);
    let l = prefs.l;
    let url = crate::config::current().server.source_url.trim().to_string();
    let source = if url.starts_with("https://") || url.starts_with("http://") {
        l.f("license.source_have", &[("link", &format!(r#"<a href="{u}" rel="noopener">{u}</a>"#, u = esc(&url)))])
    } else {
        esc(l.t("license.source_none"))
    };
    let body = format!(
        r#"{}<div class="wrap doc"><h1>{}</h1><p>{}</p><p>{source}</p><p>{}</p><p class="muted">{}</p>
<h2>{}</h2><p>{}</p><h2>{}</h2><p><a href="/licenza.txt">GNU Affero General Public License v3.0</a> · <a href="https://www.gnu.org/licenses/agpl-3.0.html" rel="noopener">gnu.org</a></p></div>{}"#,
        simple_header(l),
        esc(l.t("license.title")),
        esc(l.t("license.intro")),
        esc(l.t("license.modified")),
        esc(l.t("license.copyright")),
        esc(l.t("license.data_title")),
        esc(l.t("license.data")),
        esc(l.t("license.full")),
        footer(l)
    );
    page(&title(l, "license.title"), &prefs, &body, "")
}

pub(crate) async fn text() -> Response {
    ([(header::CONTENT_TYPE, "text/plain; charset=utf-8"), (header::CACHE_CONTROL, "public, max-age=86400")], LICENSE_TEXT).into_response()
}

#[cfg(test)]
mod tests {
    #[test]
    fn testo_della_licenza() {
        assert!(super::LICENSE_TEXT.contains("GNU AFFERO GENERAL PUBLIC LICENSE"));
        assert!(super::LICENSE_TEXT.contains("Version 3, 19 November 2007"));
    }
}
