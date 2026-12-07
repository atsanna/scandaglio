// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Stessa pagina in più lingue: esempio.it/persone.html e esempio.it/fr/persone.html
//! sono una pagina e la sua traduzione. Fra i risultati ne resta una sola, nella
//! lingua preferita da chi cerca se c'è (search.collapse_translations).

use url::Url;

/// Codici di lingua che compaiono nei percorsi e nei sottodomini.
fn is_lang_code(s: &str) -> bool {
    let s = s.to_ascii_lowercase();
    let base = s.split(['-', '_']).next().unwrap_or("");
    let rest_ok = s.len() == base.len() || (s.len() == base.len() + 3 && s[base.len() + 1..].chars().all(|c| c.is_ascii_alphabetic()));
    base.len() == 2 && rest_ok && crate::urlnorm::LANG_CODES.contains(&base)
}

/// Chiave che due traduzioni della stessa pagina hanno in comune: sito senza
/// sottodominio di lingua, percorso senza pezzi di lingua, parametri senza "lang".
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
    fn traduzioni_riconosciute() {
        let k = |u: &str| translation_key(u).unwrap();
        assert_eq!(k("https://esempio.it/persone-mario-rossi.html"), k("https://esempio.it/fr/persone-mario-rossi.html"));
        assert_eq!(k("https://www.esempio.it/en-us/prodotti/"), k("https://esempio.it/prodotti"));
        assert_eq!(k("https://fr.esempio.org/a?lang=fr&id=3"), k("https://esempio.org/a?id=3&lang=it"));
        assert_ne!(k("https://esempio.it/a"), k("https://esempio.it/b"));
        assert_ne!(k("https://esempio.it/a"), k("https://altro.it/a"));
        // "go" e "my" non sono lingue fra quelle riconosciute come pezzi di percorso.
        assert_ne!(k("https://esempio.it/go/a"), k("https://esempio.it/a"));
    }
}
