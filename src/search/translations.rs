// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Same page in several languages: esempio.it/persone.html and esempio.it/fr/persone.html
//! are a page and its translation. Only one of them stays among the results, in
//! the searcher's preferred language if available (search.collapse_translations).

use url::Url;

/// Language codes that appear in paths and subdomains.
fn is_lang_code(s: &str) -> bool {
    let s = s.to_ascii_lowercase();
    let base = s.split(['-', '_']).next().unwrap_or("");
    let rest_ok = s.len() == base.len() || (s.len() == base.len() + 3 && s[base.len() + 1..].chars().all(|c| c.is_ascii_alphabetic()));
    base.len() == 2 && rest_ok && crate::urlnorm::LANG_CODES.contains(&base)
}

/// Key shared by two translations of the same page: site without the language
/// subdomain, path without language segments, parameters without "lang".
pub(crate) fn translation_key(url: &str) -> Option<String> {
    let u = Url::parse(url).ok()?;
    let host = u.host_str()?.trim_start_matches("www.");
    let host = match host.split_once('.') {
        Some((first, rest)) if is_lang_code(first) && rest.contains('.') => rest,
        _ => host,
    };
    let path: Vec<&str> = u.path_segments()?.filter(|s| !s.is_empty() && !is_lang_code(s)).collect();
    let mut query: Vec<(String, String)> = u
        .query_pairs()
        .filter(|(k, _)| !matches!(k.to_ascii_lowercase().as_str(), "lang" | "hl" | "locale" | "language" | "lng"))
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    query.sort();
    Some(format!("{host}/{}?{:?}", path.join("/").to_lowercase(), query))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translations_recognized() {
        let k = |u: &str| translation_key(u).unwrap();
        assert_eq!(k("https://esempio.it/persone-mario-rossi.html"), k("https://esempio.it/fr/persone-mario-rossi.html"));
        assert_eq!(k("https://www.esempio.it/en-us/prodotti/"), k("https://esempio.it/prodotti"));
        assert_eq!(k("https://fr.esempio.org/a?lang=fr&id=3"), k("https://esempio.org/a?id=3&lang=it"));
        assert_ne!(k("https://esempio.it/a"), k("https://esempio.it/b"));
        assert_ne!(k("https://esempio.it/a"), k("https://altro.it/a"));
        // "go" and "my" are not among the languages recognized as path segments.
        assert_ne!(k("https://esempio.it/go/a"), k("https://esempio.it/a"));
    }
}
