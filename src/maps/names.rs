// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Names in the interface languages for points of interest and address
//! streets: from the OSM tags `name:xx` (points of interest, roads) and
//! `addr:street:xx` (addresses), kept in a text column
//! ("de\tMuseumstraße\nit\tVia Museo"). All of them are searched; the one in the
//! active language is shown, with the local name as a fallback.

use std::collections::BTreeMap;

/// Interface languages (the same as the GeoNames place names).
pub const LANGS: [&str; 6] = ["it", "en", "fr", "de", "es", "pt"];

/// An element's names by language.
pub type Names = BTreeMap<&'static str, String>;

/// If `k` is `{prefix}:{language}` for one of the interface languages, that language.
pub fn lang_of(prefix: &str, k: &str) -> Option<&'static str> {
    let rest = k.strip_prefix(prefix)?.strip_prefix(':')?;
    LANGS.iter().copied().find(|l| *l == rest)
}

/// Names as text for the archive; empty if there are none.
pub fn encode(n: &Names) -> String {
    n.iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .map(|(l, v)| format!("{l}\t{}", v.replace(['\t', '\n'], " ").trim()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// The name in language `lang`, if any.
pub fn pick<'a>(enc: &'a str, lang: &str) -> Option<&'a str> {
    enc.lines().find_map(|l| l.split_once('\t').filter(|(k, _)| *k == lang).map(|(_, v)| v)).filter(|v| !v.is_empty())
}

/// All the names, for the full-text index and for comparisons.
pub fn all(enc: &str) -> impl Iterator<Item = &str> {
    enc.lines().filter_map(|l| l.split_once('\t').map(|(_, v)| v))
}

/// The name to show: the one in the active language, otherwise the local name.
pub fn display<'a>(local: &'a str, enc: &'a str, lang: &str) -> &'a str {
    pick(enc, lang).unwrap_or(local)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_by_language() {
        assert_eq!(lang_of("name", "name:de"), Some("de"));
        assert_eq!(lang_of("name", "name:ru"), None);
        assert_eq!(lang_of("addr:street", "addr:street:fr"), Some("fr"));
        assert_eq!(lang_of("name", "name"), None);
        let mut n = Names::new();
        n.insert("it", "Via Museo".into());
        n.insert("de", "Museumstraße".into());
        n.insert("en", " ".into());
        let e = encode(&n);
        assert_eq!(e, "de\tMuseumstraße\nit\tVia Museo");
        assert_eq!(pick(&e, "de"), Some("Museumstraße"));
        assert_eq!(pick(&e, "en"), None);
        assert_eq!(display("Via Museo - Museumstraße", &e, "de"), "Museumstraße");
        assert_eq!(display("Colosseo", "", "en"), "Colosseo");
        assert_eq!(all(&e).collect::<Vec<_>>(), vec!["Museumstraße", "Via Museo"]);
    }
}
