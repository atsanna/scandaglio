// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Arricchimenti della pagina dei risultati: sitelink sotto il primo risultato
//! e «Le persone hanno chiesto anche».

use super::featured::is_question;
use super::Engine;
use crate::pagetext::PageText;
use crate::parse::Rich;
use serde::Serialize;
use tantivy::schema::Value;
use tantivy::TantivyDocument;

#[derive(Serialize, Clone, Debug)]
pub struct Sitelink {
    pub title: String,
    pub url: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct Question {
    pub question: String,
    pub answer: String,
    pub url: String,
    pub title: String,
    pub host: String,
}

/// "Contatti - Il Post" → "Contatti".
pub fn short_title(title: &str) -> String {
    let t = [" -- ", " - ", " | ", " – ", " — ", " · "].iter().fold(title, |acc, sep| acc.split(sep).next().unwrap_or(acc));
    t.trim().chars().take(60).collect()
}

/// Titolo di un sitelink: se la prima parte è il nome del sito ("Debian -- Download"),
/// conta l'ultima.
pub fn sitelink_title(full: &str, site_title: &str) -> String {
    let first = short_title(full);
    if !first.is_empty() && first != site_title {
        return first;
    }
    let last = [" -- ", " - ", " | ", " – ", " — ", " · "].iter().filter_map(|sep| full.rsplit(sep).next()).min_by_key(|s| s.len());
    last.map(|s| s.trim().chars().take(60).collect()).unwrap_or(first)
}

/// Il testo che segue un'intestazione nella pagina, come risposta breve.
fn heading_answer(body: &str, heading: &str) -> Option<String> {
    let pos = body.find(heading)?;
    let after = body[pos + heading.len()..].trim_start_matches(|c: char| c.is_whitespace() || c == ':' || c == '?');
    let mut s: String = after.chars().take(280).collect();
    if s.chars().count() < 40 {
        return None;
    }
    if let Some(i) = s.rfind(". ") {
        if i > 60 {
            s.truncate(i + 1);
        }
    }
    Some(s.replace('\n', " "))
}

impl Engine {
    fn text(&self, d: &TantivyDocument, f: tantivy::schema::Field) -> String {
        d.get_first(f).and_then(|v| v.as_str()).unwrap_or("").to_string()
    }

    pub(crate) fn rich_of(&self, d: &TantivyDocument) -> Option<Rich> {
        let s = self.text(d, self.f.rich);
        if s.is_empty() { None } else { serde_json::from_str(&s).ok() }
    }

    /// Domande dalle FAQ e dalle intestazioni dei primi risultati, con la risposta.
    /// `docs`: documenti con il loro testo (titoli interni e corpo, dall'archivio).
    pub(crate) fn questions(&self, query: &str, docs: &[(&TantivyDocument, &PageText)]) -> Vec<Question> {
        let mut out: Vec<Question> = Vec::new();
        let q_low = query.trim().to_lowercase();
        // Le domande devono parlare della ricerca: almeno una parola in comune.
        let short = |t: String| -> String { t.chars().take(6).collect() };
        let terms: Vec<String> = self
            .tokens(query)
            .into_iter()
            .filter(|t| t.chars().count() >= 3 && !super::STOPWORDS.contains(&t.as_str()))
            .map(short)
            .collect();
        if terms.is_empty() {
            return out;
        }
        let push = |out: &mut Vec<Question>, question: String, answer: String, d: &TantivyDocument| {
            let low = question.to_lowercase();
            let on_topic = self.tokens(&question).into_iter().map(short).any(|t| terms.contains(&t));
            let fits = on_topic && (12..=140).contains(&question.chars().count()) && low != q_low;
            if fits && !out.iter().any(|x| x.question.to_lowercase() == low) && out.len() < 4 {
                out.push(Question {
                    question,
                    answer,
                    url: self.text(d, self.f.url),
                    title: self.text(d, self.f.title),
                    host: self.text(d, self.f.host),
                });
            }
        };
        for &(d, t) in docs.iter().take(10) {
            if let Some(r) = self.rich_of(d) {
                for (q, a) in r.faq {
                    push(&mut out, q, a.chars().take(280).collect(), d);
                }
            }
            for h in t.headings.split(" · ") {
                let h = h.trim();
                if is_question(h) {
                    if let Some(a) = heading_answer(&t.body, h) {
                        push(&mut out, h.to_string(), a, d);
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titoli_e_risposte() {
        assert_eq!(short_title("Contatti - Il Post"), "Contatti");
        assert_eq!(sitelink_title("Debian -- Download", "Debian"), "Download");
        assert_eq!(sitelink_title("Libri - Il Post", "Il Post"), "Libri");
        let body = "Introduzione\nCome funziona il crawler?\nIl crawler visita le pagine una alla volta per ogni sito, rispettando robots.txt e le pause. Poi passa alla successiva.";
        let a = heading_answer(body, "Come funziona il crawler?").unwrap();
        assert!(a.starts_with("Il crawler visita"));
    }
}
