//! Motore di ricerca: interpretazione della query, ranking (BM25 per campo +
//! PageRank + profondità dell'URL), varietà dei domini, snippet, "Forse cercavi".

use crate::text::{self, STEM_LANGS, WORDS};
use anyhow::{Context, Result};
use serde::Serialize;
use std::collections::HashMap;
use std::path::Path;
use std::time::Instant;
use tantivy::collector::{Count, TopDocs};
use tantivy::query::{AllQuery, BooleanQuery, BoostQuery, Occur, PhraseQuery, Query, TermQuery};
use tantivy::schema::{Field, IndexRecordOption, Value};
use tantivy::snippet::SnippetGenerator;
use tantivy::{DocId, Index, IndexReader, Score, SegmentReader, TantivyDocument, Term};

pub const PER_PAGE: usize = 10;
const MAX_CANDIDATES: usize = 300;
const MAX_PER_HOST: usize = 2;

#[derive(Default, Debug)]
pub struct ParsedQuery {
    pub terms: Vec<String>,
    pub phrases: Vec<String>,
    pub excluded: Vec<String>,
    pub site: Option<String>,
    pub lang: Option<String>,
}

impl ParsedQuery {
    pub fn parse(q: &str) -> Self {
        let mut parts: Vec<(String, bool)> = Vec::new();
        let mut cur = String::new();
        let mut in_quote = false;
        let flush_words = |cur: &str, parts: &mut Vec<(String, bool)>| {
            for w in cur.split_whitespace() {
                parts.push((w.to_string(), false));
            }
        };
        for c in q.chars() {
            if c == '"' || c == '“' || c == '”' {
                if in_quote {
                    if !cur.trim().is_empty() {
                        parts.push((cur.trim().to_string(), true));
                    }
                } else {
                    flush_words(&cur, &mut parts);
                }
                cur.clear();
                in_quote = !in_quote;
            } else {
                cur.push(c);
            }
        }
        if in_quote && !cur.trim().is_empty() {
            parts.push((cur.trim().to_string(), true));
        } else {
            flush_words(&cur, &mut parts);
        }

        let mut pq = ParsedQuery::default();
        for (t, quoted) in parts {
            if quoted {
                pq.phrases.push(t);
            } else if let Some(r) = t.strip_prefix("site:") {
                let r = r.split("://").last().unwrap_or(r);
                let r = r.split('/').next().unwrap_or(r).to_lowercase();
                if !r.is_empty() {
                    pq.site = Some(r);
                }
            } else if let Some(r) = t.strip_prefix("lang:") {
                if !r.is_empty() {
                    pq.lang = Some(r.to_lowercase());
                }
            } else if t.chars().count() > 1 && t.starts_with('-') {
                pq.excluded.push(t[1..].to_string());
            } else {
                pq.terms.push(t);
            }
        }
        pq
    }

    /// Ricompone la query (per i link di "Forse cercavi").
    fn render(&self, terms: &[String]) -> String {
        let mut out: Vec<String> = terms.to_vec();
        out.extend(self.phrases.iter().map(|p| format!("\"{p}\"")));
        out.extend(self.excluded.iter().map(|e| format!("-{e}")));
        if let Some(s) = &self.site {
            out.push(format!("site:{s}"));
        }
        if let Some(l) = &self.lang {
            out.push(format!("lang:{l}"));
        }
        out.join(" ")
    }
}

#[derive(Serialize)]
pub struct Hit {
    pub url: String,
    pub host: String,
    pub crumbs: Vec<String>,
    pub title: String,
    /// HTML già sicuro: testo escapato con i termini in <b>.
    pub snippet_html: String,
    pub lang: String,
    pub score: f32,
    pub pagerank: f64,
}

#[derive(Serialize)]
pub struct Results {
    pub query: String,
    pub total: usize,
    pub page: usize,
    pub pages: usize,
    pub took_ms: f64,
    pub hits: Vec<Hit>,
    pub suggestion: Option<String>,
    /// Nessun documento con tutte le parole: risultati con solo alcune.
    pub partial: bool,
    /// Lingue e siti più presenti fra i candidati, per affinare la ricerca.
    pub facet_langs: Vec<(String, usize)>,
    pub facet_sites: Vec<(String, usize)>,
}

#[derive(Serialize)]
pub struct Stats {
    pub docs: u64,
    pub hosts: usize,
    pub langs: Vec<(String, u32)>,
    pub vocabulary: usize,
}

struct Fields {
    url: Field,
    url_words: Field,
    host: Field,
    host_suffix: Field,
    lang: Field,
    title: Field,
    description: Field,
    headings: Field,
    body: Field,
    anchor: Field,
    pagerank: Field,
}

pub struct Engine {
    index: Index,
    reader: IndexReader,
    f: Fields,
    stems: Vec<(String, Field)>,
    /// Vocabolario per "Forse cercavi": termine → numero di documenti.
    vocab: HashMap<String, u32>,
    vocab_by_len: HashMap<usize, Vec<(String, u32)>>,
    stats: Stats,
}

impl Engine {
    pub fn open(dir: &Path) -> Result<Self> {
        let index = Index::open_in_dir(dir).context("indice non trovato: lancia prima `index`")?;
        text::register_tokenizers(&index);
        let schema = index.schema();
        let g = |n: &str| schema.get_field(n).unwrap();
        let f = Fields {
            url: g("url"),
            url_words: g("url_words"),
            host: g("host"),
            host_suffix: g("host_suffix"),
            lang: g("lang"),
            title: g("title"),
            description: g("description"),
            headings: g("headings"),
            body: g("body"),
            anchor: g("anchor"),
            pagerank: g("pagerank"),
        };
        let stems = STEM_LANGS
            .iter()
            .map(|(c, _)| (c.to_string(), g(&text::stem_field_name(c))))
            .collect();
        let reader = index.reader()?;
        let searcher = reader.searcher();

        // Vocabolario dai termini di titoli e testi.
        let mut vocab: HashMap<String, u32> = HashMap::new();
        for field in [f.body, f.title] {
            for seg in searcher.segment_readers() {
                let inv = seg.inverted_index(field)?;
                let mut stream = inv.terms().stream()?;
                while stream.advance() {
                    let Ok(term) = std::str::from_utf8(stream.key()) else { continue };
                    let df = stream.value().doc_freq;
                    let len = term.chars().count();
                    if df >= 2 && (3..=24).contains(&len) && term.chars().all(char::is_alphabetic) {
                        let e = vocab.entry(term.to_string()).or_default();
                        *e = (*e).max(df);
                    }
                }
            }
        }
        let mut vocab_by_len: HashMap<usize, Vec<(String, u32)>> = HashMap::new();
        for (t, df) in &vocab {
            vocab_by_len.entry(t.chars().count()).or_default().push((t.clone(), *df));
        }

        // Statistiche: lingue e host dai dizionari dei termini.
        let mut langs: HashMap<String, u32> = HashMap::new();
        let mut hosts: std::collections::HashSet<String> = Default::default();
        for seg in searcher.segment_readers() {
            let inv = seg.inverted_index(f.lang)?;
            let mut s = inv.terms().stream()?;
            while s.advance() {
                let l = String::from_utf8_lossy(s.key()).to_string();
                *langs.entry(l).or_default() += s.value().doc_freq;
            }
            let inv = seg.inverted_index(f.host)?;
            let mut s = inv.terms().stream()?;
            while s.advance() {
                hosts.insert(String::from_utf8_lossy(s.key()).to_string());
            }
        }
        let mut langs: Vec<(String, u32)> = langs.into_iter().collect();
        langs.sort_by(|a, b| b.1.cmp(&a.1));
        let stats = Stats { docs: searcher.num_docs(), hosts: hosts.len(), langs, vocabulary: vocab.len() };

        Ok(Engine { index, reader, f, stems, vocab, vocab_by_len, stats })
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    fn analyze(&self, analyzer: &str, s: &str) -> Vec<String> {
        text::analyze(&self.index, analyzer, s)
    }

    fn term_q(field: Field, tok: &str, boost: f32) -> Box<dyn Query> {
        let tq = TermQuery::new(Term::from_field_text(field, tok), IndexRecordOption::WithFreqs);
        Box::new(BoostQuery::new(Box::new(tq), boost))
    }

    fn phrase_q(field: Field, toks: &[String], boost: f32) -> Box<dyn Query> {
        let terms = toks.iter().map(|t| Term::from_field_text(field, t)).collect();
        Box::new(BoostQuery::new(Box::new(PhraseQuery::new(terms)), boost))
    }

    /// Una parola della query: deve comparire in almeno un campo.
    fn word_clause(&self, word: &str) -> Option<Box<dyn Query>> {
        let toks = self.analyze(WORDS, word);
        if toks.is_empty() {
            return None;
        }
        let f = &self.f;
        let mut should: Vec<(Occur, Box<dyn Query>)> = Vec::new();
        if toks.len() == 1 {
            for (field, boost) in [
                (f.title, 3.0),
                (f.anchor, 2.0),
                (f.headings, 1.5),
                (f.url_words, 1.5),
                (f.description, 1.2),
                (f.body, 1.0),
            ] {
                should.push((Occur::Should, Self::term_q(field, &toks[0], boost)));
            }
            // Forme flesse: "gatti" trova "gatto" nelle pagine in italiano, e così via.
            for (code, field) in &self.stems {
                let st = self.analyze(&text::stem_field_name(code), word);
                if st.len() == 1 {
                    should.push((Occur::Should, Self::term_q(*field, &st[0], 0.6)));
                }
            }
        } else {
            // Più token da una sola parola (ideogrammi, parole con trattino): frase.
            for (field, boost) in [(f.title, 3.0), (f.anchor, 2.0), (f.body, 1.0)] {
                should.push((Occur::Should, Self::phrase_q(field, &toks, boost)));
            }
        }
        Some(Box::new(BooleanQuery::new(should)))
    }

    fn phrase_clause(&self, phrase: &str) -> Option<Box<dyn Query>> {
        let toks = self.analyze(WORDS, phrase);
        match toks.len() {
            0 => None,
            1 => self.word_clause(phrase),
            _ => {
                let f = &self.f;
                let should = [(f.title, 3.0), (f.anchor, 2.0), (f.headings, 1.5), (f.body, 1.0)]
                    .into_iter()
                    .map(|(field, b)| (Occur::Should, Self::phrase_q(field, &toks, b)))
                    .collect();
                Some(Box::new(BooleanQuery::new(should)))
            }
        }
    }

    fn build_query(&self, pq: &ParsedQuery, all_words: bool) -> Option<Box<dyn Query>> {
        let mut clauses: Vec<(Occur, Box<dyn Query>)> = Vec::new();
        let word_occur = if all_words { Occur::Must } else { Occur::Should };
        let mut positive = false;
        for t in &pq.terms {
            if let Some(c) = self.word_clause(t) {
                clauses.push((word_occur, c));
                positive = true;
            }
        }
        for p in &pq.phrases {
            if let Some(c) = self.phrase_clause(p) {
                clauses.push((Occur::Must, c));
                positive = true;
            }
        }
        let mut filtered = false;
        if let Some(site) = &pq.site {
            let t = Term::from_field_text(self.f.host_suffix, site);
            clauses.push((Occur::Must, Box::new(TermQuery::new(t, IndexRecordOption::Basic))));
            filtered = true;
        }
        if let Some(lang) = &pq.lang {
            let t = Term::from_field_text(self.f.lang, lang);
            clauses.push((Occur::Must, Box::new(TermQuery::new(t, IndexRecordOption::Basic))));
            filtered = true;
        }
        if !positive {
            if !filtered {
                return None;
            }
            clauses.push((Occur::Must, Box::new(AllQuery)));
        }
        for e in &pq.excluded {
            for tok in self.analyze(WORDS, e) {
                for field in [self.f.title, self.f.body] {
                    let t = Term::from_field_text(field, &tok);
                    clauses.push((Occur::MustNot, Box::new(TermQuery::new(t, IndexRecordOption::Basic))));
                }
            }
        }
        Some(Box::new(BooleanQuery::new(clauses)))
    }

    /// Parola sconosciuta o rarissima: la più vicina fra quelle frequenti.
    fn closest(&self, tok: &str, df: u32) -> Option<String> {
        let len = tok.chars().count();
        let maxd = if len <= 4 { 1 } else { 2 };
        let first = tok.chars().next()?;
        let mut best: Option<(usize, u32, &str)> = None;
        for l in len.saturating_sub(maxd)..=len + maxd {
            let Some(cands) = self.vocab_by_len.get(&l) else { continue };
            for (w, wdf) in cands {
                if *wdf < (df * 10).max(3) {
                    continue;
                }
                if !w.starts_with(first) && !w.ends_with(&tok[tok.len().saturating_sub(2)..]) {
                    continue;
                }
                let d = strsim::osa_distance(tok, w);
                if d == 0 || d > maxd {
                    continue;
                }
                let better = match best {
                    None => true,
                    Some((bd, bdf, _)) => d < bd || (d == bd && *wdf > bdf),
                };
                if better {
                    best = Some((d, *wdf, w));
                }
            }
        }
        best.map(|(_, _, w)| w.to_string())
    }

    fn suggest(&self, pq: &ParsedQuery) -> Option<String> {
        let mut changed = false;
        let mut out = Vec::new();
        for t in &pq.terms {
            let toks = self.analyze(WORDS, t);
            let candidate = match toks.as_slice() {
                [tok] if tok.chars().count() >= 3 && tok.chars().all(char::is_alphabetic) => {
                    let df = self.vocab.get(tok).copied().unwrap_or(0);
                    if df >= 3 { None } else { self.closest(tok, df) }
                }
                _ => None,
            };
            match candidate {
                Some(c) => {
                    out.push(c);
                    changed = true;
                }
                None => out.push(t.clone()),
            }
        }
        changed.then(|| pq.render(&out))
    }

    pub fn search(&self, q: &str, page: usize) -> Result<Results> {
        let start = Instant::now();
        let page = page.max(1);
        let pq = ParsedQuery::parse(q);
        let searcher = self.reader.searcher();
        let mut empty = Results {
            query: q.to_string(),
            total: 0,
            page,
            pages: 0,
            took_ms: 0.0,
            hits: vec![],
            suggestion: None,
            partial: false,
            facet_langs: vec![],
            facet_sites: vec![],
        };
        let Some(mut query) = self.build_query(&pq, true) else {
            return Ok(empty);
        };

        let run = |query: &dyn Query| -> Result<(Vec<(f32, tantivy::DocAddress)>, usize)> {
            let collector = TopDocs::with_limit(MAX_CANDIDATES).tweak_score(|seg: &SegmentReader| {
                let pr = seg.fast_fields().f64("pagerank").unwrap().first_or_default_col(1.0);
                let depth = seg.fast_fields().u64("depth").unwrap().first_or_default_col(0);
                move |doc: DocId, score: Score| {
                    let p = pr.get_val(doc);
                    let d = depth.get_val(doc);
                    score * (1.0 + 0.35 * (1.0 + p).ln() as f32) / (1.0 + 0.04 * d as f32)
                }
            });
            Ok(searcher.search(query, &(collector, Count))?)
        };
        let (mut top, mut total) = run(&*query)?;
        if total == 0 && pq.terms.len() >= 2 {
            if let Some(q2) = self.build_query(&pq, false) {
                let (t2, n2) = run(&*q2)?;
                if n2 > 0 {
                    top = t2;
                    total = n2;
                    query = q2;
                    empty.partial = true;
                }
            }
        }
        let suggestion = if total < 5 { self.suggest(&pq) } else { None };

        // Varietà: al massimo due risultati per sito in cima, gli altri in fondo.
        let mut per_host: HashMap<String, usize> = HashMap::new();
        let mut first = Vec::new();
        let mut rest = Vec::new();
        let mut docs: HashMap<tantivy::DocAddress, TantivyDocument> = HashMap::new();
        let mut lang_count: HashMap<String, usize> = HashMap::new();
        for (score, addr) in top {
            let doc: TantivyDocument = searcher.doc(addr)?;
            let lang = doc.get_first(self.f.lang).and_then(|v| v.as_str()).unwrap_or("");
            if !lang.is_empty() {
                *lang_count.entry(lang.to_string()).or_default() += 1;
            }
            let host = doc.get_first(self.f.host).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let n = per_host.entry(host).or_default();
            *n += 1;
            if *n <= MAX_PER_HOST { first.push((score, addr)) } else { rest.push((score, addr)) }
            docs.insert(addr, doc);
        }
        first.extend(rest);
        let top_n = |m: HashMap<String, usize>, n: usize| {
            let mut v: Vec<(String, usize)> = m.into_iter().collect();
            v.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            v.truncate(n);
            v
        };
        let facet_langs = top_n(lang_count, 8);
        let facet_sites = top_n(per_host, 8);

        let pages = first.len().div_ceil(PER_PAGE);
        let mut snippets = SnippetGenerator::create(&searcher, &*query, self.f.body)?;
        snippets.set_max_num_chars(240);
        let mut hits = Vec::new();
        for (score, addr) in first.into_iter().skip((page - 1) * PER_PAGE).take(PER_PAGE) {
            let doc = &docs[&addr];
            let get = |field: Field| doc.get_first(field).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let url = get(self.f.url);
            let body = get(self.f.body);
            let snippet = snippets.snippet(&body);
            let snippet_html = if !snippet.is_empty() && !snippet.highlighted().is_empty() {
                snippet.to_html()
            } else {
                let desc = get(self.f.description);
                let plain = if desc.is_empty() { body.chars().take(240).collect() } else { desc };
                crate::web::esc(&plain)
            };
            let mut title = get(self.f.title);
            if title.is_empty() {
                title = url.clone();
            }
            let host = get(self.f.host);
            let crumbs = url::Url::parse(&url)
                .ok()
                .and_then(|u| {
                    u.path_segments().map(|s| {
                        s.filter(|x| !x.is_empty())
                            .take(3)
                            .map(|x| {
                                let x = percent_decode(x);
                                if x.chars().count() > 30 { format!("{}…", x.chars().take(30).collect::<String>()) } else { x }
                            })
                            .collect()
                    })
                })
                .unwrap_or_default();
            hits.push(Hit {
                url,
                host,
                crumbs,
                title,
                snippet_html,
                lang: get(self.f.lang),
                score,
                pagerank: doc.get_first(self.f.pagerank).and_then(|v| v.as_f64()).unwrap_or(0.0),
            });
        }

        Ok(Results {
            query: q.to_string(),
            total,
            page,
            pages,
            took_ms: start.elapsed().as_secs_f64() * 1000.0,
            hits,
            suggestion,
            partial: empty.partial,
            facet_langs,
            facet_sites,
        })
    }
}

fn percent_decode(s: &str) -> String {
    url::form_urlencoded::parse(format!("x={}", s.replace('+', "%2B")).as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_else(|| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn interpreta_query() {
        let pq = ParsedQuery::parse(r#"gatto "divano rosso" -cane site:it.wikipedia.org lang:it"#);
        assert_eq!(pq.terms, vec!["gatto"]);
        assert_eq!(pq.phrases, vec!["divano rosso"]);
        assert_eq!(pq.excluded, vec!["cane"]);
        assert_eq!(pq.site.as_deref(), Some("it.wikipedia.org"));
        assert_eq!(pq.lang.as_deref(), Some("it"));
    }
}
