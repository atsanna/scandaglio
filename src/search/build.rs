// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Costruzione della query tantivy: campi pesati, forme flesse, frasi, filtri.

use super::query::{ParsedQuery, Scope, Word};
use super::{Engine, SearchOptions, Vertical};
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
        let c = crate::config::current();
        let s = &c.search;
        match scope {
            Scope::Any => vec![
                (f.title, s.weight_title),
                (f.anchor, s.weight_anchor),
                (f.headings, s.weight_headings),
                (f.url_words, s.weight_url),
                (f.description, s.weight_description),
                (f.body, s.weight_body),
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
                // Sinonimi: "auto" trova anche "automobile", con peso più basso.
                for syn in super::synonyms::synonyms(&toks[0]) {
                    let st = self.analyze(WORDS, syn);
                    for (field, boost) in [(self.f.title, 1.5), (self.f.anchor, 1.0), (self.f.body, 0.5)] {
                        let q = if st.len() == 1 { Self::term_q(field, &st[0], boost) } else { Self::phrase_q(field, &st, boost) };
                        should.push((Occur::Should, q));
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
        // Token con la loro posizione; ogni * lascia un posto libero ("il * di Roma").
        let mut toks: Vec<(usize, String)> = Vec::new();
        let mut pos = 0;
        for piece in phrase.split_whitespace() {
            if piece == "*" {
                pos += 1;
                continue;
            }
            for t in self.analyze(WORDS, piece) {
                toks.push((pos, t));
                pos += 1;
            }
        }
        match toks.len() {
            0 => None,
            1 => self.word_clause(&Word { text: phrase.replace('*', " ").trim().to_string(), scope }, verbatim),
            _ => {
                let should = self
                    .scope_fields(scope)
                    .into_iter()
                    .filter(|(field, _)| *field != self.f.description)
                    .map(|(field, b)| {
                        let terms = toks.iter().map(|(p, t)| (*p, Term::from_field_text(field, t))).collect();
                        let q: Box<dyn Query> = Box::new(BoostQuery::new(Box::new(PhraseQuery::new_with_offset(terms)), b));
                        (Occur::Should, q)
                    })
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
        let basic = |field: Field, v: &str| -> Box<dyn Query> {
            Box::new(TermQuery::new(Term::from_field_text(field, v), IndexRecordOption::Basic))
        };
        match o.vertical {
            Vertical::All => {}
            // Immagini: le pagine con tutte le parole; quelle che le hanno anche nelle
            // didascalie salgono (le immagini si scelgono poi in image_hits: didascalia
            // con tutte le parole, o pagina che parla proprio di quello).
            Vertical::Images => {
                let toks: Vec<String> = pq.words().iter().flat_map(|w| self.analyze(WORDS, w)).collect();
                for t in &toks {
                    clauses.push((Occur::Should, Box::new(tantivy::query::BoostQuery::new(basic(self.f.img_alt, t), 2.0))));
                }
            }
            Vertical::News => {
                let since = chrono::Utc::now().timestamp() - crate::config::current().search.news_days * 86_400;
                let lb = Bound::Included(Term::from_field_i64(self.f.date, since));
                clauses.push((Occur::Must, Box::new(RangeQuery::new(lb, Bound::Unbounded))));
            }
            Vertical::Video => clauses.push((Occur::Must, basic(self.f.kind, "video"))),
        }
        let (filters, filtered) = self.filter_clauses(pq, o);
        clauses.extend(filters);
        if !positive {
            if !filtered {
                return None;
            }
            clauses.push((Occur::Must, Box::new(AllQuery)));
        }
        Some(Box::new(BooleanQuery::new(clauses)))
    }

    /// I filtri della ricerca, senza le parole: sito, tipo di file, lingua, date,
    /// profilo, SafeSearch, siti esclusi e parole escluse. Valgono anche per le
    /// immagini trovate per contenuto. Il secondo valore dice se c'è un filtro
    /// che da solo basta a cercare (sito, tipo di file, lingua o date).
    pub(crate) fn filter_clauses(&self, pq: &ParsedQuery, o: &SearchOptions) -> (Vec<(Occur, Box<dyn Query>)>, bool) {
        let mut clauses: Vec<(Occur, Box<dyn Query>)> = Vec::new();
        let mut filtered = false;
        let basic = |field: Field, v: &str| -> Box<dyn Query> {
            Box::new(TermQuery::new(Term::from_field_text(field, v), IndexRecordOption::Basic))
        };
        // Modalità offline: solo le pagine dei pacchetti scaricati.
        if crate::config::current().kiwix.offline_mode {
            clauses.push((Occur::Must, basic(self.f.kind, super::OFFLINE_KIND)));
            filtered = true;
        }
        if let Some(site) = &pq.site {
            clauses.push((Occur::Must, basic(self.f.host_suffix, site)));
            filtered = true;
        }
        if let Some(ft) = &pq.filetype {
            clauses.push((Occur::Must, basic(self.f.filetype, ft)));
            filtered = true;
        }
        for site in &pq.exclude_sites {
            clauses.push((Occur::MustNot, basic(self.f.host_suffix, site)));
        }
        if let Some(p) = &o.profile {
            clauses.extend(self.profile_clauses(&p.profile));
        }
        if o.safe {
            let adult = Term::from_field_u64(self.f.adult, 1);
            clauses.push((Occur::MustNot, Box::new(TermQuery::new(adult, IndexRecordOption::Basic))));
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
        (clauses, filtered)
    }
}
