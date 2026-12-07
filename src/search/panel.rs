// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Knowledge panel: if the query is the title of a Wikipedia article in the
//! index, its summary is shown beside the results.

use super::query::{ParsedQuery, Scope};
use super::Engine;
use serde::Serialize;
use tantivy::collector::TopDocs;
use tantivy::query::{BooleanQuery, Occur, PhraseQuery, Query, TermQuery};
use tantivy::schema::{IndexRecordOption, Value};
use tantivy::{TantivyDocument, Term};

#[derive(Serialize, Clone, Debug)]
pub struct Panel {
    pub title: String,
    pub summary: String,
    pub url: String,
    pub lang: String,
    /// The same article in other languages: (language, address).
    pub others: Vec<(String, String)>,
}

/// Opening lines of articles that are not the summary.
const BOILERPLATE: &[&str] = &[
    "da wikipedia", "from wikipedia", "aus wikipedia", "de wikipédia", "de wikipedia", "disambigua",
    "coordinate", "coordinates", "questa voce", "this article", "for other uses", "per altri significati",
];

/// "Roma - Wikipedia" → "Roma".
fn clean_title(t: &str) -> &str {
    [" - ", " — ", " – ", " | "].iter().fold(t, |acc, sep| acc.split(sep).next().unwrap_or(acc)).trim()
}

/// First real paragraph of the article, at most ~420 characters and cut at a sentence end.
fn summary(body: &str) -> Option<String> {
    let para = body.lines().map(str::trim).find(|l| {
        let low = l.to_lowercase();
        l.chars().count() >= 120 && !BOILERPLATE.iter().any(|b| low.starts_with(b))
    })?;
    let mut s: String = para.chars().take(420).collect();
    // strip note references: [1], [nota 2]
    while let (Some(a), Some(b)) = (s.find('['), s.find(']')) {
        if b > a && b - a < 12 { s.replace_range(a..=b, ""); } else { break; }
    }
    if s.chars().count() >= 420 {
        if let Some(i) = s.rfind(". ") { s.truncate(i + 1); } else { s.push('…'); }
    }
    Some(s)
}

impl Engine {
    pub fn panel(&self, q: &str, pref_lang: Option<&str>) -> Option<Panel> {
        let pq = ParsedQuery::parse(q);
        let plain = pq.phrases.is_empty() && pq.site.is_none() && pq.before.is_none() && pq.after.is_none()
            && pq.groups.iter().all(|g| g.len() == 1 && g[0].scope == Scope::Any);
        if !plain || pq.groups.is_empty() {
            return None;
        }
        let words: Vec<&str> = pq.groups.iter().map(|g| g[0].text.as_str()).collect();
        let toks = self.tokens(&words.join(" "));
        if toks.is_empty() || toks.len() > 6 {
            return None;
        }
        let title_q: Box<dyn Query> = if toks.len() == 1 {
            Box::new(TermQuery::new(Term::from_field_text(self.f.title, &toks[0]), IndexRecordOption::Basic))
        } else {
            Box::new(PhraseQuery::new(toks.iter().map(|t| Term::from_field_text(self.f.title, t)).collect()))
        };
        let wiki = TermQuery::new(Term::from_field_text(self.f.host_suffix, "wikipedia.org"), IndexRecordOption::Basic);
        let query = BooleanQuery::new(vec![(Occur::Must, title_q), (Occur::Must, Box::new(wiki))]);
        let searcher = self.reader.searcher();
        let top = searcher.search(&query, &TopDocs::with_limit(40).order_by_score()).ok()?;
        let mut found: Vec<(String, String, String, String)> = Vec::new(); // language, url, title, text
        let mut docs: Vec<TantivyDocument> = Vec::new();
        for (_, addr) in top {
            let doc: TantivyDocument = searcher.doc(addr).ok()?;
            let get = |f| doc.get_first(f).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let title = get(self.f.title);
            let clean = clean_title(&title);
            if self.tokens(clean) == toks && !found.iter().any(|f| f.1 == get(self.f.url)) {
                found.push((get(self.f.lang), get(self.f.url), clean.to_string(), String::new()));
                docs.push(doc);
            }
        }
        // The text of the articles found, from the store in a single pass.
        for (f, t) in found.iter_mut().zip(self.texts_of(&docs.iter().collect::<Vec<_>>())) {
            f.3 = t.body;
        }
        let pick = pref_lang
            .and_then(|l| found.iter().position(|f| f.0 == l))
            .or_else(|| found.iter().position(|f| summary(&f.3).is_some()))?;
        let (lang, url, title, body) = found[pick].clone();
        let others = found.iter().enumerate().filter(|(i, _)| *i != pick).take(8).map(|(_, f)| (f.0.clone(), f.1.clone())).collect();
        Some(Panel { title, summary: summary(&body)?, url, lang, others })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_and_summaries() {
        assert_eq!(clean_title("Roma - Wikipedia"), "Roma");
        assert_eq!(clean_title("Europa — Wikipédia"), "Europa");
        let body = "Da Wikipedia, l'enciclopedia libera.\nRoma[1] è la capitale d'Italia e il comune più popoloso del paese, con circa 2,7 milioni di abitanti: è anche il capoluogo della regione Lazio.";
        let s = summary(body).unwrap();
        assert!(s.starts_with("Roma è la capitale"));
    }
}
