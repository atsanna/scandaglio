//! Costruzione della query tantivy: campi pesati, forme flesse, frasi, filtri.

use super::query::{ParsedQuery, Scope, Word};
use super::{Engine, SearchOptions};
use crate::text::{self, WORDS};
use std::ops::Bound;
use tantivy::query::{AllQuery, BooleanQuery, BoostQuery, Occur, PhraseQuery, Query, RangeQuery, TermQuery};
use tantivy::schema::{Field, IndexRecordOption};
use tantivy::Term;

impl Engine {
    pub(crate) fn term_q(field: Field, tok: &str, boost: f32) -> Box<dyn Query> {
        let tq = TermQuery::new(Term::from_field_text(field, tok), IndexRecordOption::WithFreqs);
        Box::new(BoostQuery::new(Box::new(tq), boost))
    }

    pub(crate) fn phrase_q(field: Field, toks: &[String], boost: f32) -> Box<dyn Query> {
        let terms = toks.iter().map(|t| Term::from_field_text(field, t)).collect();
        Box::new(BoostQuery::new(Box::new(PhraseQuery::new(terms)), boost))
    }

    pub(crate) fn scope_fields(&self, scope: Scope) -> Vec<(Field, f32)> {
        let f = &self.f;
        match scope {
            Scope::Any => vec![
                (f.title, 3.0),
                (f.anchor, 2.0),
                (f.headings, 1.5),
                (f.url_words, 1.5),
                (f.description, 1.2),
                (f.body, 1.0),
            ],
            Scope::Title => vec![(f.title, 1.0)],
            Scope::Url => vec![(f.url_words, 1.0)],
            Scope::Text => vec![(f.body, 1.0)],
        }
    }

    /// Una parola della query: deve comparire in almeno uno dei campi ammessi.
    pub(crate) fn word_clause(&self, w: &Word, verbatim: bool) -> Option<Box<dyn Query>> {
        let text = if w.scope == Scope::Url {
            w.text.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect()
        } else {
            w.text.clone()
        };
        let toks = self.analyze(WORDS, &text);
        if toks.is_empty() {
            return None;
        }
        let mut should: Vec<(Occur, Box<dyn Query>)> = Vec::new();
        let fields = self.scope_fields(w.scope);
        if toks.len() == 1 {
            for (field, boost) in fields {
                should.push((Occur::Should, Self::term_q(field, &toks[0], boost)));
            }
            // Forme flesse: "gatti" trova "gatto" nelle pagine in italiano, e così via.
            if w.scope == Scope::Any && !verbatim {
                for (code, field) in &self.stems {
                    let st = self.analyze(&text::stem_field_name(code), &w.text);
                    if st.len() == 1 {
                        should.push((Occur::Should, Self::term_q(*field, &st[0], 0.6)));
                    }
                }
            }
        } else {
            // Più token da una sola parola (ideogrammi, parole con trattino): frase.
            for (field, boost) in fields {
                should.push((Occur::Should, Self::phrase_q(field, &toks, boost)));
            }
        }
        Some(Box::new(BooleanQuery::new(should)))
    }

    pub(crate) fn phrase_clause(&self, phrase: &str, scope: Scope, verbatim: bool) -> Option<Box<dyn Query>> {
        let toks = self.analyze(WORDS, phrase);
        match toks.len() {
            0 => None,
            1 => self.word_clause(&Word { text: phrase.to_string(), scope }, verbatim),
            _ => {
                let should = self
                    .scope_fields(scope)
                    .into_iter()
                    .filter(|(field, _)| *field != self.f.description)
                    .map(|(field, b)| (Occur::Should, Self::phrase_q(field, &toks, b)))
                    .collect();
                Some(Box::new(BooleanQuery::new(should)))
            }
        }
    }

    pub(crate) fn build_query(&self, pq: &ParsedQuery, o: &SearchOptions, all_words: bool) -> Option<Box<dyn Query>> {
        let mut clauses: Vec<(Occur, Box<dyn Query>)> = Vec::new();
        let word_occur = if all_words { Occur::Must } else { Occur::Should };
        let mut positive = false;
        for group in &pq.groups {
            let mut alts: Vec<Box<dyn Query>> =
                group.iter().filter_map(|w| self.word_clause(w, o.verbatim)).collect();
            let q: Box<dyn Query> = match alts.len() {
                0 => continue,
                1 => alts.pop().unwrap(),
                _ => Box::new(BooleanQuery::new(alts.into_iter().map(|a| (Occur::Should, a)).collect())),
            };
            clauses.push((word_occur, q));
            positive = true;
        }
        for (p, scope) in &pq.phrases {
            if let Some(c) = self.phrase_clause(p, *scope, o.verbatim) {
                clauses.push((Occur::Must, c));
                positive = true;
            }
        }
        let mut filtered = false;
        let basic = |field: Field, v: &str| -> Box<dyn Query> {
            Box::new(TermQuery::new(Term::from_field_text(field, v), IndexRecordOption::Basic))
        };
        if let Some(site) = &pq.site {
            clauses.push((Occur::Must, basic(self.f.host_suffix, site)));
            filtered = true;
        }
        if let Some(lang) = pq.lang.as_ref().or(o.lang.as_ref()) {
            clauses.push((Occur::Must, basic(self.f.lang, lang)));
            filtered = true;
        }
        let lower = match (pq.after, o.since) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => a.or(b),
        };
        if lower.is_some() || pq.before.is_some() {
            let lb = lower.map_or(Bound::Unbounded, |v| Bound::Included(Term::from_field_i64(self.f.date, v)));
            let ub = pq.before.map_or(Bound::Unbounded, |v| Bound::Excluded(Term::from_field_i64(self.f.date, v)));
            clauses.push((Occur::Must, Box::new(RangeQuery::new(lb, ub))));
            filtered = true;
        }
        if !positive {
            if !filtered {
                return None;
            }
            clauses.push((Occur::Must, Box::new(AllQuery)));
        }
        // Siti esclusi dall'amministrazione (peso 0).
        if o.use_boosts {
            for site in self.boosts().excluded() {
                clauses.push((Occur::MustNot, basic(self.f.host_suffix, site)));
            }
        }
        for e in &pq.excluded {
            for tok in self.analyze(WORDS, e) {
                for field in [self.f.title, self.f.body] {
                    clauses.push((Occur::MustNot, basic(field, &tok)));
                }
            }
        }
        Some(Box::new(BooleanQuery::new(clauses)))
    }
}
