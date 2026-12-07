// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Nomi nelle lingue dell'interfaccia per punti di interesse e vie degli
//! indirizzi: dai tag OSM `name:xx` (punti di interesse, strade) e
//! `addr:street:xx` (indirizzi), tenuti in una colonna di testo
//! («de\tMuseumstraße\nit\tVia Museo»). Si cercano tutti, si mostra quello della
//! lingua attiva, col nome locale come ripiego.

use std::collections::BTreeMap;

/// Lingue dell'interfaccia (le stesse dei nomi dei luoghi di GeoNames).
pub const LANGS: [&str; 6] = ["it", "en", "fr", "de", "es", "pt"];

/// Nomi per lingua di un elemento.
pub type Names = BTreeMap<&'static str, String>;

/// Se `k` è `{prefix}:{lingua}` per una delle lingue dell'interfaccia, la lingua.
pub fn lang_of(prefix: &str, k: &str) -> Option<&'static str> {
    let rest = k.strip_prefix(prefix)?.strip_prefix(':')?;
    LANGS.iter().copied().find(|l| *l == rest)
}

/// Nomi in forma di testo per l'archivio; vuoto se non ce ne sono.
pub fn encode(n: &Names) -> String {
    n.iter()
        .filter(|(_, v)| !v.trim().is_empty())
        .map(|(l, v)| format!("{l}\t{}", v.replace(['\t', '\n'], " ").trim()))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Il nome nella lingua `lang`, se c'è.
pub fn pick<'a>(enc: &'a str, lang: &str) -> Option<&'a str> {
    enc.lines().find_map(|l| l.split_once('\t').filter(|(k, _)| *k == lang).map(|(_, v)| v)).filter(|v| !v.is_empty())
}

/// Tutti i nomi, per l'indice a testo completo e per i confronti.
pub fn all(enc: &str) -> impl Iterator<Item = &str> {
    enc.lines().filter_map(|l| l.split_once('\t').map(|(_, v)| v))
}

/// Il nome da mostrare: quello della lingua attiva, altrimenti il nome locale.
pub fn display<'a>(local: &'a str, enc: &'a str, lang: &str) -> &'a str {
    pick(enc, lang).unwrap_or(local)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nomi_per_lingua() {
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
