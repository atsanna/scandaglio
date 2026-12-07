// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Qualità di una pagina (1 = normale): abbassa pagine troppo corte, fatte
//! quasi solo di link, con parole ripetute in modo innaturale, o pagine di
//! errore mascherate da pagine normali.

use super::docs::Doc;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::HashMap;

/// Per ogni pagina: (link in uscita, caratteri del testo dei link).
pub(crate) fn link_stats(conn: &Connection) -> Result<HashMap<i64, (u32, u64)>> {
    let mut st = conn.prepare("SELECT src, count(*), sum(length(anchor)) FROM links GROUP BY src")?;
    let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, (r.get::<_, u32>(1)?, r.get::<_, i64>(2)?.max(0) as u64))))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Titoli e inizi di pagina che indicano un errore («soft 404»).
const ERROR_MARKS: &[&str] = &[
    "404", "not found", "page not found", "pagina non trovata", "pagina non disponibile", "seite nicht gefunden",
    "page introuvable", "no encontrada", "error 404", "access denied", "accesso negato", "forbidden",
];

pub(crate) fn quality(d: &Doc, links: Option<&(u32, u64)>) -> f64 {
    let mut q: f64 = 1.0;
    let words: Vec<&str> = d.body.split_whitespace().collect();
    let n = words.len();
    if n < 50 {
        q *= 0.6;
    } else if n < 150 {
        q *= 0.85;
    }
    // Pagine fatte quasi solo di link (menu, indici, fattorie di link).
    let chars = d.body.chars().count().max(1) as f64;
    if let Some((_, anchor_chars)) = links {
        let density = *anchor_chars as f64 / chars;
        if density > 0.5 {
            q *= 0.6;
        } else if density > 0.3 {
            q *= 0.8;
        }
    }
    let title = d.title.to_lowercase();
    let start: String = d.body.chars().take(200).collect::<String>().to_lowercase();
    if ERROR_MARKS.iter().any(|m| title.contains(m)) || (n < 120 && ERROR_MARKS.iter().any(|m| start.contains(m))) {
        q *= 0.15;
    }
    if title.trim() == "redirect" || title.starts_with("redirecting") {
        q *= 0.3;
    }
    if d.title.trim().is_empty() {
        q *= 0.8;
    }
    // Parole ripetute: la più frequente oltre il 6% del testo.
    if n > 100 {
        let mut freq: HashMap<String, usize> = HashMap::new();
        for w in &words {
            if w.chars().count() >= 4 {
                *freq.entry(w.to_lowercase()).or_default() += 1;
            }
        }
        let top = freq.values().copied().max().unwrap_or(0);
        if top as f64 / n as f64 > 0.06 {
            q *= 0.6;
        }
    }
    let letters: Vec<char> = d.title.chars().filter(|c| c.is_alphabetic()).collect();
    if letters.len() > 15 && letters.iter().filter(|c| c.is_uppercase()).count() * 10 > letters.len() * 8 {
        q *= 0.85;
    }
    q.clamp(0.05, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(title: &str, body: &str) -> Doc {
        Doc {
            id: 1, url: String::new(), host: String::new(), title: title.into(), description: String::new(),
            headings: String::new(), body: body.into(), lang: String::new(), published: 0,
            fetched_at: 0, rich: String::new(), images: String::new(), og_image: String::new(), filetype: String::new(), trackers: -1, offline: false,
        }
    }

    #[test]
    fn segnali() {
        let good = "Il gatto domestico è un piccolo mammifero carnivoro. ".repeat(30);
        assert!(quality(&doc("Gatto", &good), None) > 0.5);
        assert!(quality(&doc("Pagina non trovata", "La pagina richiesta non esiste."), None) < 0.1);
        let stuffed = "compra scarpe compra scarpe offerta scarpe ".repeat(40);
        assert!(quality(&doc("Scarpe", &stuffed), None) <= 0.6);
        assert!(quality(&doc("Indice", &good), Some(&(300, good.len() as u64))) <= 0.6);
    }
}
