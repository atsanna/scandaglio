// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! License and source code: the /license page (AGPL-3.0-or-later, where to
//! find the code of this installation, third-party data and models) and the full
//! license text at /license.txt. Section 13 of the AGPL requires offering the
//! source code to those who use the service over a network: the «Source code»
//! link at the bottom of every page leads to server.source_url or here.

use super::layout::{footer, page, simple_header, title};
use super::prefs::Prefs;
use super::util::esc;
use axum::http::{header, HeaderMap};
use axum::response::{Html, IntoResponse, Response};

/// The license text, the same LICENSE file as in the source code.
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
<h2>{}</h2><p>{}</p><h2>{}</h2><p><a href="/license.txt">GNU Affero General Public License v3.0</a> · <a href="https://www.gnu.org/licenses/agpl-3.0.html" rel="noopener">gnu.org</a></p></div>{}"#,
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
    fn license_text() {
        assert!(super::LICENSE_TEXT.contains("GNU AFFERO GENERAL PUBLIC LICENSE"));
        assert!(super::LICENSE_TEXT.contains("Version 3, 19 November 2007"));
    }
}
