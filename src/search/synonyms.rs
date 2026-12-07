// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Sinonimi e abbreviazioni comuni, in italiano e in inglese. Ogni parola di un
//! gruppo trova anche le altre, con un peso più basso della parola esatta.

use std::collections::HashMap;
use std::sync::LazyLock;

const GROUPS: &[&[&str]] = &[
    &["auto", "automobile", "macchina", "autovettura"],
    &["car", "automobile"],
    &["moto", "motocicletta", "motociclo"],
    &["bici", "bicicletta"],
    &["bike", "bicycle"],
    &["tv", "televisione", "televisore"],
    &["foto", "fotografia", "fotografie"],
    &["photo", "photograph", "picture"],
    &["cell", "cellulare", "telefonino", "smartphone"],
    &["phone", "smartphone", "cellphone"],
    &["pc", "computer", "elaboratore"],
    &["laptop", "notebook", "portatile"],
    &["mail", "email", "posta elettronica"],
    &["web", "internet"],
    &["sito", "sito web"],
    &["website", "site"],
    &["app", "applicazione"],
    &["software", "programma"],
    &["film", "pellicola"],
    &["movie", "film"],
    &["medico", "dottore"],
    &["doctor", "physician"],
    &["casa", "abitazione"],
    &["house", "home"],
    &["lavoro", "impiego", "occupazione"],
    &["job", "work", "employment"],
    &["ricetta", "ricette"],
    &["recipe", "recipes"],
    &["notizie", "news", "novità"],
    &["meteo", "previsioni del tempo"],
    &["weather", "forecast"],
    &["usa", "stati uniti", "stati uniti d'america"],
    &["us", "united states", "usa"],
    &["uk", "regno unito", "gran bretagna"],
    &["united kingdom", "britain", "uk"],
    &["ue", "unione europea"],
    &["eu", "european union"],
    &["onu", "nazioni unite"],
    &["un", "united nations"],
    &["nyc", "new york"],
    &["ia", "intelligenza artificiale"],
    &["ai", "artificial intelligence"],
    &["covid", "coronavirus", "sars-cov-2"],
    &["linux", "gnu/linux"],
    &["js", "javascript"],
    &["py", "python"],
    &["universita", "ateneo"],
    &["university", "college"],
    &["prezzo", "costo"],
    &["price", "cost"],
    &["comprare", "acquistare"],
    &["buy", "purchase"],
    &["gratis", "gratuito", "gratuita"],
    &["free", "gratis"],
];

static MAP: LazyLock<HashMap<&'static str, Vec<&'static str>>> = LazyLock::new(|| {
    let mut m: HashMap<&str, Vec<&str>> = HashMap::new();
    for g in GROUPS {
        for w in g.iter() {
            let e = m.entry(*w).or_default();
            for other in g.iter().filter(|o| *o != w) {
                if !e.contains(other) {
                    e.push(other);
                }
            }
        }
    }
    m
});

/// Sinonimi di una parola (già in minuscolo e senza accenti).
pub fn synonyms(word: &str) -> &'static [&'static str] {
    MAP.get(word).map(|v| v.as_slice()).unwrap_or(&[])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gruppi() {
        assert!(synonyms("auto").contains(&"automobile"));
        assert!(synonyms("automobile").contains(&"car"));
        assert!(synonyms("ue").contains(&"unione europea"));
        assert!(synonyms("zebra").is_empty());
    }
}
