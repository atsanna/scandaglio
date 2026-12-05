//! Motore di ricerca: interpretazione della query (operatori in stile Google),
//! ranking (BM25 per campo + PageRank + profondità dell'URL + lingua preferita),
//! varietà dei domini, snippet, "Forse cercavi", ricerche correlate,
//! pagine simili, copia cache, completamento.

use crate::text::{self, STEM_LANGS, WORDS};
use anyhow::{Context, Result};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::ops::Bound;
use std::path::Path;
use std::time::Instant;
use tantivy::collector::{Count, TopDocs};
use tantivy::query::{
    AllQuery, BooleanQuery, BoostQuery, MoreLikeThisQuery, Occur, PhraseQuery, Query, RangeQuery,
    TermQuery,
};
use tantivy::schema::{Field, IndexRecordOption, Value};
use tantivy::snippet::SnippetGenerator;
use tantivy::{
    DocAddress, DocId, Index, IndexReader, Score, Searcher, SegmentReader, TantivyDocument, Term,
};
use unicode_segmentation::UnicodeSegmentation;

const MAX_CANDIDATES: usize = 300;

/// Parole vuote delle lingue più presenti: non servono come ricerche correlate.
const STOPWORDS: &[&str] = &[
    // italiano
    "il", "lo", "la", "gli", "le", "un", "una", "uno", "di", "da", "del", "della", "dei", "delle",
    "dello", "degli", "nel", "nella", "nei", "con", "per", "tra", "fra", "che", "non", "sono",
    "come", "più", "anche", "alla", "alle", "agli", "dal", "dalla", "sul", "sulla", "questo", "questa",
    // inglese
    "the", "and", "for", "with", "from", "that", "this", "are", "was", "you", "your", "our", "all",
    "new", "about", "more", "home", "page", "how", "what", "who", "its", "into", "than", "can", "has",
    // tedesco
    "der", "die", "das", "und", "den", "dem", "des", "ein", "eine", "einer", "mit", "von", "für",
    "auf", "ist", "im", "zu", "zum", "zur", "sich", "nicht", "auch", "aus", "bei", "über", "wie",
    // francese
    "les", "des", "une", "dans", "pour", "par", "sur", "avec", "qui", "que", "est", "aux", "pas", "plus",
    // spagnolo e portoghese
    "los", "las", "del", "con", "para", "por", "una", "que", "como", "más", "dos", "das", "uma", "com",
    "não", "nos", "nas", "pelo", "pela",
    // olandese
    "het", "een", "van", "voor", "met", "zijn", "niet", "ook", "naar",
];
const MAX_PER_HOST: usize = 2;

/// Dove deve comparire una parola.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Scope {
    #[default]
    Any,
    Title,
    Url,
    Text,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Word {
    pub text: String,
    pub scope: Scope,
}

#[derive(Default, Debug)]
pub struct ParsedQuery {
    /// Gruppi in AND; dentro un gruppo le alternative sono in OR.
    pub groups: Vec<Vec<Word>>,
    pub phrases: Vec<(String, Scope)>,
    pub excluded: Vec<String>,
    pub site: Option<String>,
    pub lang: Option<String>,
    /// Inizio (incluso) e fine (esclusa) dell'intervallo di date, secondi Unix.
    pub after: Option<i64>,
    pub before: Option<i64>,
}

const OPERATORS: &[&str] = &[
    "site", "lang", "before", "after", "intitle", "inurl", "intext", "allintitle", "allinurl",
    "allintext",
];

/// "2024", "2024-03", "2024-03-05" (anche con /) → inizio del periodo.
pub fn parse_day(s: &str) -> Option<i64> {
    let s = s.replace('/', "-");
    let mut it = s.split('-');
    let y: i32 = it.next()?.parse().ok()?;
    let m: u32 = it.next().map(|x| x.parse().ok()).unwrap_or(Some(1))?;
    let d: u32 = it.next().map(|x| x.parse().ok()).unwrap_or(Some(1))?;
    chrono::NaiveDate::from_ymd_opt(y, m, d).map(|d| d.and_hms_opt(0, 0, 0).unwrap().and_utc().timestamp())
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
        let mut all_scope = Scope::Any;
        let mut pending_scope: Option<Scope> = None;
        let mut join_next = false;
        let push_word = |pq: &mut ParsedQuery, w: Word, join_next: &mut bool| {
            match pq.groups.last_mut() {
                Some(last) if *join_next => last.push(w),
                _ => pq.groups.push(vec![w]),
            }
            *join_next = false;
        };
        for (t, quoted) in parts {
            if quoted {
                let scope = pending_scope.take().unwrap_or(all_scope);
                pq.phrases.push((t, scope));
                join_next = false;
                continue;
            }
            if t == "OR" || t == "|" {
                join_next = !pq.groups.is_empty();
                continue;
            }
            let lower = t.to_lowercase();
            let (op, val) = match lower.split_once(':') {
                Some((o, _)) if OPERATORS.contains(&o) => (o.to_string(), t[o.len() + 1..].to_string()),
                _ => (String::new(), t.clone()),
            };
            let scope_of = |o: &str| match o.trim_start_matches("all") {
                "intitle" => Scope::Title,
                "inurl" => Scope::Url,
                _ => Scope::Text,
            };
            match op.as_str() {
                "site" => {
                    let r = val.split("://").last().unwrap_or(&val);
                    let r = r.split('/').next().unwrap_or(r).to_lowercase();
                    if !r.is_empty() {
                        pq.site = Some(r);
                    }
                }
                "lang" if !val.is_empty() => pq.lang = Some(val.to_lowercase()),
                "after" => pq.after = parse_day(&val),
                "before" => pq.before = parse_day(&val),
                "intitle" | "inurl" | "intext" => {
                    if val.is_empty() {
                        pending_scope = Some(scope_of(&op));
                    } else {
                        push_word(&mut pq, Word { text: val, scope: scope_of(&op) }, &mut join_next);
                    }
                }
                "allintitle" | "allinurl" | "allintext" => {
                    all_scope = scope_of(&op);
                    if !val.is_empty() {
                        push_word(&mut pq, Word { text: val, scope: all_scope }, &mut join_next);
                    }
                }
                _ => {
                    if t.chars().count() > 1 && t.starts_with('-') {
                        pq.excluded.push(t[1..].to_string());
                    } else {
                        push_word(&mut pq, Word { text: t, scope: all_scope }, &mut join_next);
                    }
                }
            }
        }
        pq
    }

    /// Tutte le parole cercate, senza operatori.
    pub fn words(&self) -> Vec<&str> {
        let mut v: Vec<&str> = self.groups.iter().flatten().map(|w| w.text.as_str()).collect();
        for (p, _) in &self.phrases {
            v.extend(p.split_whitespace());
        }
        v
    }
}

/// Opzioni della ricerca (da Strumenti e Impostazioni).
#[derive(Clone, Debug)]
pub struct SearchOptions {
    pub page: usize,
    pub per_page: usize,
    /// Solo pagine dal momento indicato in poi (secondi Unix).
    pub since: Option<i64>,
    /// Solo pagine in questa lingua.
    pub lang: Option<String>,
    /// Alla lettera: niente forme flesse, niente correzioni, niente risultati parziali.
    pub verbatim: bool,
    /// Lingua da favorire nell'ordinamento.
    pub pref_lang: Option<String>,
}

impl Default for SearchOptions {
    fn default() -> Self {
        SearchOptions { page: 1, per_page: 10, since: None, lang: None, verbatim: false, pref_lang: None }
    }
}

#[derive(Serialize)]
pub struct Hit {
    pub id: u64,
    pub url: String,
    pub host: String,
    pub crumbs: Vec<String>,
    pub title: String,
    /// HTML già sicuro: testo escapato con i termini in <b>.
    pub snippet_html: String,
    pub lang: String,
    /// Data di pubblicazione dichiarata dalla pagina (secondi Unix).
    pub published: Option<i64>,
    pub score: f32,
    pub pagerank: f64,
}

#[derive(Serialize, Default)]
pub struct Results {
    pub query: String,
    pub total: usize,
    pub page: usize,
    pub per_page: usize,
    pub pages: usize,
    pub took_ms: f64,
    pub hits: Vec<Hit>,
    pub suggestion: Option<String>,
    /// Nessun documento con tutte le parole: risultati con solo alcune.
    pub partial: bool,
    /// Lingue e siti più presenti fra i candidati, per affinare la ricerca.
    pub facet_langs: Vec<(String, usize)>,
    pub facet_sites: Vec<(String, usize)>,
    pub related: Vec<String>,
}

pub struct Cached {
    pub url: String,
    pub title: String,
    pub body: String,
    pub lang: String,
    /// Quando la pagina è stata scaricata.
    pub fetched: i64,
    /// Data di pubblicazione dichiarata, se nota.
    pub published: Option<i64>,
}

#[derive(Serialize)]
pub struct Stats {
    pub docs: u64,
    pub hosts: usize,
    pub langs: Vec<(String, u32)>,
    pub vocabulary: usize,
    pub dated: u64,
}

struct Fields {
    id: Field,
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
    date: Field,
    published: Field,
    fetched: Field,
}

pub struct Engine {
    index: Index,
    reader: IndexReader,
    f: Fields,
    stems: Vec<(String, Field)>,
    /// Vocabolario per "Forse cercavi" e completamento: termine → documenti.
    vocab: HashMap<String, u32>,
    vocab_by_len: HashMap<usize, Vec<(String, u32)>>,
    vocab_sorted: Vec<(String, u32)>,
    stats: Stats,
}

impl Engine {
    pub fn open(dir: &Path) -> Result<Self> {
        let index = Index::open_in_dir(dir).context("indice non trovato: lancia prima `index`")?;
        text::register_tokenizers(&index);
        let schema = index.schema();
        let g = |n: &str| schema.get_field(n).with_context(|| format!("campo {n} assente: ricostruisci l'indice"));
        let f = Fields {
            id: g("id")?,
            url: g("url")?,
            url_words: g("url_words")?,
            host: g("host")?,
            host_suffix: g("host_suffix")?,
            lang: g("lang")?,
            title: g("title")?,
            description: g("description")?,
            headings: g("headings")?,
            body: g("body")?,
            anchor: g("anchor")?,
            pagerank: g("pagerank")?,
            date: g("date")?,
            published: g("published")?,
            fetched: g("fetched")?,
        };
        let stems = STEM_LANGS
            .iter()
            .map(|(c, _)| Ok((c.to_string(), g(&text::stem_field_name(c))?)))
            .collect::<Result<Vec<_>>>()?;
        let reader = index.reader()?;
        let searcher = reader.searcher();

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
        let mut vocab_sorted: Vec<(String, u32)> = vocab.iter().map(|(t, d)| (t.clone(), *d)).collect();
        vocab_sorted.sort();

        let mut langs: HashMap<String, u32> = HashMap::new();
        let mut hosts: HashSet<String> = HashSet::new();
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
        langs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
        // Pagine con una data di pubblicazione dichiarata.
        let mut dated = 0u64;
        for seg in searcher.segment_readers() {
            let col = seg.fast_fields().i64("published")?.first_or_default_col(0);
            dated += (0..seg.max_doc()).filter(|&d| !seg.is_deleted(d) && col.get_val(d) > 0).count() as u64;
        }
        let stats = Stats { docs: searcher.num_docs(), hosts: hosts.len(), langs, vocabulary: vocab.len(), dated };

        Ok(Engine { index, reader, f, stems, vocab, vocab_by_len, vocab_sorted, stats })
    }

    pub fn stats(&self) -> &Stats {
        &self.stats
    }

    /// Token di ricerca di un testo (minuscole, senza accenti).
    pub fn tokens(&self, s: &str) -> Vec<String> {
        self.analyze(WORDS, s)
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

    fn scope_fields(&self, scope: Scope) -> Vec<(Field, f32)> {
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
    fn word_clause(&self, w: &Word, verbatim: bool) -> Option<Box<dyn Query>> {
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

    fn phrase_clause(&self, phrase: &str, scope: Scope, verbatim: bool) -> Option<Box<dyn Query>> {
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

    fn build_query(&self, pq: &ParsedQuery, o: &SearchOptions, all_words: bool) -> Option<Box<dyn Query>> {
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
        for e in &pq.excluded {
            for tok in self.analyze(WORDS, e) {
                for field in [self.f.title, self.f.body] {
                    clauses.push((Occur::MustNot, basic(field, &tok)));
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
        let tail: String = tok.chars().rev().take(2).collect::<Vec<_>>().into_iter().rev().collect();
        let mut best: Option<(usize, u32, &str)> = None;
        for l in len.saturating_sub(maxd)..=len + maxd {
            let Some(cands) = self.vocab_by_len.get(&l) else { continue };
            for (w, wdf) in cands {
                if *wdf < (df * 10).max(3) {
                    continue;
                }
                if !w.starts_with(first) && !w.ends_with(&tail) {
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

    /// "Forse cercavi": sostituisce nella query originale le parole sospette.
    fn suggest(&self, q: &str, pq: &ParsedQuery) -> Option<String> {
        let mut fixes: HashMap<String, String> = HashMap::new();
        for w in pq.groups.iter().flatten() {
            let toks = self.analyze(WORDS, &w.text);
            if let [tok] = toks.as_slice() {
                if tok.chars().count() >= 3 && tok.chars().all(char::is_alphabetic) {
                    let df = self.vocab.get(tok).copied().unwrap_or(0);
                    if df < 3 {
                        if let Some(c) = self.closest(tok, df) {
                            fixes.insert(w.text.to_lowercase(), c);
                        }
                    }
                }
            }
        }
        if fixes.is_empty() {
            return None;
        }
        let out: Vec<String> = q
            .split_whitespace()
            .map(|t| {
                let (prefix, word) = match t.split_once(':') {
                    Some((p, w)) if OPERATORS.contains(&p.to_lowercase().as_str()) => (format!("{p}:"), w),
                    _ => (String::new(), t),
                };
                match fixes.get(&word.to_lowercase()) {
                    Some(c) => format!("{prefix}{c}"),
                    None => t.to_string(),
                }
            })
            .collect();
        Some(out.join(" "))
    }

    fn run(
        &self,
        searcher: &Searcher,
        query: &dyn Query,
        o: &SearchOptions,
    ) -> Result<(Vec<(f32, DocAddress)>, usize)> {
        let pref = o.pref_lang.as_deref().map(text::lang_code).unwrap_or(0);
        let collector = TopDocs::with_limit(MAX_CANDIDATES).tweak_score(move |seg: &SegmentReader| {
            let pr = seg.fast_fields().f64("pagerank").unwrap().first_or_default_col(1.0);
            let depth = seg.fast_fields().u64("depth").unwrap().first_or_default_col(0);
            let lang = seg.fast_fields().u64("lang_code").unwrap().first_or_default_col(0);
            move |doc: DocId, score: Score| {
                let p = pr.get_val(doc);
                let d = depth.get_val(doc);
                let lang_boost = if pref != 0 && lang.get_val(doc) == pref { 1.35 } else { 1.0 };
                score * (1.0 + 0.35 * (1.0 + p).ln() as f32) / (1.0 + 0.04 * d as f32) * lang_boost
            }
        });
        Ok(searcher.search(query, &(collector, Count))?)
    }

    pub fn search(&self, q: &str, o: &SearchOptions) -> Result<Results> {
        let start = Instant::now();
        let pq = ParsedQuery::parse(q);
        let searcher = self.reader.searcher();
        let mut res = Results { query: q.to_string(), page: o.page.max(1), per_page: o.per_page, ..Default::default() };
        let Some(mut query) = self.build_query(&pq, o, true) else {
            return Ok(res);
        };
        let (mut top, mut total) = self.run(&searcher, &*query, o)?;
        if total == 0 && pq.groups.len() >= 2 && !o.verbatim {
            if let Some(q2) = self.build_query(&pq, o, false) {
                let (t2, n2) = self.run(&searcher, &*q2, o)?;
                if n2 > 0 {
                    top = t2;
                    total = n2;
                    query = q2;
                    res.partial = true;
                }
            }
        }
        if total < 5 && !o.verbatim {
            res.suggestion = self.suggest(q, &pq);
        }
        let words: Vec<String> = pq.words().iter().map(|w| w.to_lowercase()).collect();
        self.assemble(&searcher, top, total, Some(&*query), &words, o, &mut res)?;
        res.took_ms = start.elapsed().as_secs_f64() * 1000.0;
        Ok(res)
    }

    fn find(&self, searcher: &Searcher, id: u64) -> Result<Option<(DocAddress, TantivyDocument)>> {
        let q = TermQuery::new(Term::from_field_u64(self.f.id, id), IndexRecordOption::Basic);
        let top = searcher.search(&q, &TopDocs::with_limit(1).order_by_score())?;
        match top.first() {
            Some((_, addr)) => Ok(Some((*addr, searcher.doc(*addr)?))),
            None => Ok(None),
        }
    }

    /// Pagine simili a una pagina dell'indice (per contenuto).
    pub fn similar(&self, id: u64, o: &SearchOptions) -> Result<Option<(String, Results)>> {
        let start = Instant::now();
        let searcher = self.reader.searcher();
        let Some((addr, doc)) = self.find(&searcher, id)? else { return Ok(None) };
        let title = doc.get_first(self.f.title).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let ndocs = searcher.num_docs();
        let mlt = MoreLikeThisQuery::builder()
            .with_min_doc_frequency(2)
            .with_max_doc_frequency((ndocs / 8).max(3))
            .with_min_term_frequency(2)
            .with_max_query_terms(30)
            .with_min_word_length(3)
            .with_document(addr);
        let not_self = TermQuery::new(Term::from_field_u64(self.f.id, id), IndexRecordOption::Basic);
        let query = BooleanQuery::new(vec![
            (Occur::Must, Box::new(mlt) as Box<dyn Query>),
            (Occur::MustNot, Box::new(not_self)),
        ]);
        let (top, total) = self.run(&searcher, &query, o)?;
        let mut res = Results { query: String::new(), page: o.page.max(1), per_page: o.per_page, ..Default::default() };
        self.assemble(&searcher, top, total, None, &[], o, &mut res)?;
        res.took_ms = start.elapsed().as_secs_f64() * 1000.0;
        Ok(Some((title, res)))
    }

    /// Copia del testo archiviato di una pagina.
    pub fn cached(&self, id: u64) -> Result<Option<Cached>> {
        let searcher = self.reader.searcher();
        let Some((_, doc)) = self.find(&searcher, id)? else { return Ok(None) };
        let s = |f: Field| doc.get_first(f).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let published = doc.get_first(self.f.published).and_then(|v| v.as_i64()).unwrap_or(0);
        Ok(Some(Cached {
            url: s(self.f.url),
            title: s(self.f.title),
            body: s(self.f.body),
            lang: s(self.f.lang),
            fetched: doc.get_first(self.f.fetched).and_then(|v| v.as_i64()).unwrap_or(0),
            published: (published > 0).then_some(published),
        }))
    }

    /// Completamenti dell'ultima parola digitata, dalle parole più diffuse.
    pub fn complete(&self, q: &str) -> Vec<String> {
        if q.ends_with(char::is_whitespace) || q.trim().is_empty() {
            return vec![];
        }
        let (head, last) = match q.rfind(char::is_whitespace) {
            Some(i) => (&q[..=i], &q[i + 1..]),
            None => ("", q),
        };
        if last.contains(':') || last.starts_with('-') || last.starts_with('"') {
            return vec![];
        }
        let Some(prefix) = self.analyze(WORDS, last).pop() else { return vec![] };
        if prefix.chars().count() < 2 {
            return vec![];
        }
        let start = self.vocab_sorted.partition_point(|(t, _)| t.as_str() < prefix.as_str());
        let mut cands: Vec<&(String, u32)> = self.vocab_sorted[start..]
            .iter()
            .take_while(|(t, _)| t.starts_with(&prefix))
            .filter(|(t, _)| t != &prefix)
            .collect();
        cands.sort_by(|a, b| b.1.cmp(&a.1));
        cands.into_iter().take(8).map(|(t, _)| format!("{head}{t}")).collect()
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble(
        &self,
        searcher: &Searcher,
        top: Vec<(f32, DocAddress)>,
        total: usize,
        snippet_query: Option<&dyn Query>,
        query_words: &[String],
        o: &SearchOptions,
        res: &mut Results,
    ) -> Result<()> {
        let per_page = o.per_page.clamp(5, 50);
        let page = o.page.max(1);

        // Varietà: al massimo due risultati per sito in cima, gli altri in fondo.
        let mut per_host: HashMap<String, usize> = HashMap::new();
        let mut first = Vec::new();
        let mut rest = Vec::new();
        let mut docs: HashMap<DocAddress, TantivyDocument> = HashMap::new();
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

        // Ricerche correlate: parole che ricorrono nei titoli dei primi risultati,
        // su siti diversi, escluse quelle troppo comuni nell'indice.
        if !query_words.is_empty() {
            let ndocs = searcher.num_docs().max(1) as f64;
            let mut seen_in: HashMap<String, HashSet<String>> = HashMap::new();
            let mut display: HashMap<String, String> = HashMap::new();
            for (_, addr) in first.iter().take(40) {
                let doc = &docs[addr];
                let title = doc.get_first(self.f.title).and_then(|v| v.as_str()).unwrap_or("");
                let host = doc.get_first(self.f.host).and_then(|v| v.as_str()).unwrap_or("");
                for w in title.unicode_words() {
                    let lw = w.to_lowercase();
                    if lw.chars().count() < 3
                        || !lw.chars().all(char::is_alphabetic)
                        || query_words.contains(&lw)
                        || STOPWORDS.contains(&lw.as_str())
                    {
                        continue;
                    }
                    let Some(folded) = self.analyze(WORDS, &lw).pop() else { continue };
                    let df = self.vocab.get(&folded).copied().unwrap_or(0) as f64;
                    if df / ndocs > 0.08 || query_words.iter().any(|q| self.analyze(WORDS, q).pop() == Some(folded.clone())) {
                        continue;
                    }
                    seen_in.entry(folded.clone()).or_default().insert(host.to_string());
                    display.entry(folded).or_insert(lw);
                }
            }
            let mut cands: Vec<(String, usize)> =
                seen_in.into_iter().map(|(k, h)| (k, h.len())).filter(|(_, n)| *n >= 2).collect();
            cands.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            res.related = cands
                .into_iter()
                .take(8)
                .map(|(k, _)| format!("{} {}", res.query.trim(), display[&k]))
                .collect();
        }

        res.total = total;
        res.per_page = per_page;
        res.page = page;
        res.pages = first.len().div_ceil(per_page);
        res.facet_langs = top_n(lang_count, 8);
        res.facet_sites = top_n(per_host, 8);

        let snippets = match snippet_query {
            Some(q) => {
                let mut g = SnippetGenerator::create(searcher, q, self.f.body)?;
                g.set_max_num_chars(240);
                Some(g)
            }
            None => None,
        };
        for (score, addr) in first.into_iter().skip((page - 1) * per_page).take(per_page) {
            let doc = &docs[&addr];
            let get = |field: Field| doc.get_first(field).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let url = get(self.f.url);
            let body = get(self.f.body);
            let snippet_html = match snippets.as_ref().map(|g| g.snippet(&body)) {
                Some(s) if !s.highlighted().is_empty() => s.to_html(),
                _ => {
                    let desc = get(self.f.description);
                    let plain = if desc.is_empty() { body.chars().take(240).collect() } else { desc };
                    crate::web::esc(&plain)
                }
            };
            let mut title = get(self.f.title);
            if title.is_empty() {
                title = url.clone();
            }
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
            let published = doc.get_first(self.f.published).and_then(|v| v.as_i64()).filter(|t| *t > 0);
            res.hits.push(Hit {
                id: doc.get_first(self.f.id).and_then(|v| v.as_u64()).unwrap_or(0),
                url,
                host: get(self.f.host),
                crumbs,
                title,
                snippet_html,
                lang: get(self.f.lang),
                published,
                score,
                pagerank: doc.get_first(self.f.pagerank).and_then(|v| v.as_f64()).unwrap_or(0.0),
            });
        }
        Ok(())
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

    fn w(t: &str, scope: Scope) -> Word {
        Word { text: t.into(), scope }
    }

    #[test]
    fn interpreta_query() {
        let pq = ParsedQuery::parse(r#"gatto "divano rosso" -cane site:it.wikipedia.org lang:it"#);
        assert_eq!(pq.groups, vec![vec![w("gatto", Scope::Any)]]);
        assert_eq!(pq.phrases, vec![("divano rosso".to_string(), Scope::Any)]);
        assert_eq!(pq.excluded, vec!["cane"]);
        assert_eq!(pq.site.as_deref(), Some("it.wikipedia.org"));
        assert_eq!(pq.lang.as_deref(), Some("it"));
    }

    #[test]
    fn operatori_google() {
        let pq = ParsedQuery::parse(r#"roma OR milano intitle:storia inurl:wiki after:2020 before:2024-06"#);
        assert_eq!(pq.groups[0], vec![w("roma", Scope::Any), w("milano", Scope::Any)]);
        assert_eq!(pq.groups[1], vec![w("storia", Scope::Title)]);
        assert_eq!(pq.groups[2], vec![w("wiki", Scope::Url)]);
        assert_eq!(pq.after, parse_day("2020-01-01"));
        assert_eq!(pq.before, parse_day("2024-06-01"));
        let pq = ParsedQuery::parse(r#"allintitle: rust linguaggio intitle:"sistema solare""#);
        assert_eq!(pq.groups, vec![vec![w("rust", Scope::Title)], vec![w("linguaggio", Scope::Title)]]);
        assert_eq!(pq.phrases, vec![("sistema solare".to_string(), Scope::Title)]);
        assert_eq!(parse_day("2024-02-30"), None);
    }
}
