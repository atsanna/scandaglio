// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Search engine: shared types and engine state. The logic lives in the
//! submodules: query (parsing), build (tantivy query), run (search),
//! assemble (results page), spell (corrections and completion), open.

mod assemble;
#[cfg(test)]
mod bench;
mod boosts;
mod build;
mod extras;
mod featured;
mod images;
mod lookup;
mod open;
mod panel;
mod profile;
mod quality;
mod query;
mod rerank;
mod run;
mod semantic;
mod sites;
mod spell;
mod synonyms;
mod texts;
mod translations;
mod visual;

pub use boosts::Boosts;
pub use extras::{Question, Sitelink};
pub use featured::Featured;
pub use images::ImageHit;
pub use panel::Panel;
pub use query::ParsedQuery;
pub use semantic::Semantic;
pub use visual::Visual;

use crate::text::{self, WORDS};
use serde::Serialize;
use std::collections::HashMap;
use std::sync::{Arc, RwLock};
use tantivy::schema::Field;
use tantivy::{Index, IndexReader};

/// Value of the kind field for the pages of offline packages (Kiwix): with
/// kiwix.offline_mode the search is limited to these.
pub const OFFLINE_KIND: &str = "_offline";

/// Stopwords of the most common languages: useless as related searches.
pub(crate) const STOPWORDS: &[&str] = &[
    // Italian
    "il", "lo", "la", "gli", "le", "un", "una", "uno", "di", "da", "del", "della", "dei", "delle",
    "dello", "degli", "nel", "nella", "nei", "con", "per", "tra", "fra", "che", "non", "sono",
    "come", "più", "anche", "alla", "alle", "agli", "dal", "dalla", "sul", "sulla", "questo", "questa",
    // English
    "the", "and", "for", "with", "from", "that", "this", "are", "was", "you", "your", "our", "all",
    "new", "about", "more", "home", "page", "how", "what", "who", "its", "into", "than", "can", "has",
    // German
    "der", "die", "das", "und", "den", "dem", "des", "ein", "eine", "einer", "mit", "von", "für",
    "auf", "ist", "im", "zu", "zum", "zur", "sich", "nicht", "auch", "aus", "bei", "über", "wie",
    // French
    "les", "des", "une", "dans", "pour", "par", "sur", "avec", "qui", "que", "est", "aux", "pas", "plus",
    // Spanish and Portuguese
    "los", "las", "del", "con", "para", "por", "una", "que", "como", "más", "dos", "das", "uma", "com",
    "não", "nos", "nas", "pelo", "pela",
    // Dutch
    "het", "een", "van", "voor", "met", "zijn", "niet", "ook", "naar",
];

/// Search options (from Tools and Settings).
#[derive(Clone, Debug)]
pub struct SearchOptions {
    pub page: usize,
    pub per_page: usize,
    /// Only pages from the given moment on (Unix seconds).
    pub since: Option<i64>,
    /// Only pages in this language.
    pub lang: Option<String>,
    /// Verbatim: no inflected forms, no corrections, no partial results.
    pub verbatim: bool,
    /// Language to favour in ranking.
    pub pref_lang: Option<String>,
    /// Apply site weights (false only for the admin preview).
    pub use_boosts: bool,
    /// SafeSearch: excludes adult sites.
    pub safe: bool,
    /// Tab: all results, images, news, video.
    pub vertical: Vertical,
    /// Semantic search, if the model is available.
    pub semantic: bool,
    /// Interface language: among translations of the same page, this one is preferred.
    pub ui_lang: Option<String>,
    /// Ranking profile chosen for this search (filters, weights, changed values).
    pub profile: Option<Arc<crate::profiles::Active>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize)]
pub enum Vertical {
    #[default]
    All,
    Images,
    News,
    Video,
}

impl Default for SearchOptions {
    fn default() -> Self {
        SearchOptions { page: 1, per_page: crate::config::current().search.results_per_page, since: None, lang: None, verbatim: false, pref_lang: None, use_boosts: true, safe: true, vertical: Vertical::All, semantic: true, ui_lang: None, profile: None }
    }
}

#[derive(Serialize, Clone)]
pub struct Hit {
    pub id: u64,
    pub url: String,
    pub host: String,
    pub crumbs: Vec<String>,
    pub title: String,
    /// Already safe HTML: escaped text with the terms in <b>.
    pub snippet_html: String,
    pub lang: String,
    /// Publication date declared by the page (Unix seconds).
    pub published: Option<i64>,
    pub score: f32,
    pub pagerank: f64,
    /// Structured data for the rich result.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rich: Option<crate::parse::Rich>,
    /// Other pages of the same site, under the first result.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sitelinks: Vec<Sitelink>,
    /// Thumbnail (news and video), served by our server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
    /// Distinct third-party trackers of the page, if known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trackers: Option<i64>,
    /// Text quality score (from 0 to 5), if computed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quality: Option<f32>,
}

#[derive(Serialize, Default, Clone)]
pub struct Results {
    pub query: String,
    pub total: usize,
    pub page: usize,
    pub per_page: usize,
    pub pages: usize,
    pub took_ms: f64,
    pub hits: Vec<Hit>,
    pub suggestion: Option<String>,
    /// No document with all the words: results with only some of them.
    pub partial: bool,
    /// Most frequent languages and sites among the candidates, to refine the search.
    pub facet_langs: Vec<(String, usize)>,
    pub facet_sites: Vec<(String, usize)>,
    pub related: Vec<String>,
    /// Instant answer (calculation, conversion, time).
    pub answer: Option<crate::answers::Answer>,
    /// Knowledge panel from Wikipedia.
    pub panel: Option<Panel>,
    /// Sentence answering the question.
    pub featured: Option<Featured>,
    /// "People also ask".
    pub questions: Vec<Question>,
    /// Images tab.
    pub images: Vec<ImageHit>,
    /// Semantic search contributed to the order.
    pub semantic: bool,
    /// No page with the words: results related by meaning.
    pub semantic_only: bool,
    /// The reranker reordered the top results.
    pub reranked: bool,
}

pub struct Cached {
    pub url: String,
    pub title: String,
    pub body: String,
    pub lang: String,
    /// When the page was fetched.
    pub fetched: i64,
    /// Declared publication date, if known.
    pub published: Option<i64>,
}

/// Index words: term → documents, by length, in alphabetical order.
pub(crate) struct Vocab {
    pub(crate) map: HashMap<String, u32>,
    pub(crate) by_len: HashMap<usize, Vec<(String, u32)>>,
    pub(crate) sorted: Vec<(String, u32)>,
}

#[derive(Serialize, Clone)]
pub struct Stats {
    pub docs: u64,
    pub hosts: usize,
    pub langs: Vec<(String, u32)>,
    pub vocabulary: usize,
    pub dated: u64,
    /// The same figures for the offline package pages only (offline mode).
    pub offline: OfflineStats,
}

/// Pages, sites and languages of the offline package pages in the index.
#[derive(Clone, Default, Debug, Serialize)]
pub struct OfflineStats {
    pub docs: u64,
    pub hosts: usize,
    pub langs: Vec<(String, u32)>,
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
    rich: Field,
    kind: Field,
    filetype: Field,
    adult: Field,
    images: Field,
    img_alt: Field,
    og_image: Field,
    /// Third-party trackers; missing in indexes built before they were counted.
    trackers: Option<Field>,
}

pub struct Engine {
    /// Data folder (the one containing the index), for the models.
    data: std::path::PathBuf,
    index: Index,
    reader: IndexReader,
    f: Fields,
    stems: Vec<(String, Field)>,
    /// Vocabulary for "Did you mean" and completion, ready shortly after opening.
    vocab: Arc<std::sync::OnceLock<Vocab>>,
    /// Per-site statistics, computed on first request.
    site_stats: std::sync::OnceLock<HashMap<String, sites::SiteIndexStats>>,
    stats: Stats,
    /// Site weights, replaceable while the server is running.
    boosts: RwLock<Arc<Boosts>>,
    /// Model and page vectors, if available.
    semantic: Option<Semantic>,
    /// Image vectors and model to search them by content, if enabled and available.
    visual: Option<Visual>,
    /// Text quality scores (data/quality.bin), if present.
    quality: Option<quality::QualityIndex>,
    /// The crawler's store, from which the page text is read.
    archive: crate::pagetext::Archive,
    /// Index built before the text was kept only in the store: it still stores it.
    text_stored: bool,
}

impl Engine {
    /// Pages with a semantic vector (0 if semantic search is disabled).
    pub fn semantic_vectors(&self) -> usize {
        self.semantic.as_ref().map_or(0, |s| s.vectors_len())
    }

    pub fn boosts(&self) -> Arc<Boosts> {
        self.boosts.read().unwrap().clone()
    }

    pub fn set_boosts(&self, b: Boosts) {
        *self.boosts.write().unwrap() = Arc::new(b);
    }

    /// Index statistics (the vocabulary counts 0 until it is ready).
    pub fn stats(&self) -> Stats {
        let mut s = self.stats.clone();
        s.vocabulary = self.vocab().map_or(0, |v| v.map.len());
        s
    }

    pub(crate) fn vocab(&self) -> Option<&Vocab> {
        self.vocab.get()
    }

    /// Search tokens of a text (lowercase, without accents).
    pub fn tokens(&self, s: &str) -> Vec<String> {
        self.analyze(WORDS, s)
    }

    pub(crate) fn analyze(&self, analyzer: &str, s: &str) -> Vec<String> {
        text::analyze(&self.index, analyzer, s)
    }
}

/// Number of path segments of an address: /a/b → 2.
pub(crate) fn docs_depth(url: &str) -> usize {
    url::Url::parse(url).ok().and_then(|u| u.path_segments().map(|s| s.filter(|x| !x.is_empty()).count())).unwrap_or(0)
}
