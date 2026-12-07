// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Motore di ricerca: tipi condivisi e stato del motore. La logica sta nei
//! sottomoduli: query (interpretazione), build (query tantivy), run (ricerca),
//! assemble (pagina dei risultati), spell (correzioni e completamento), open.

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

/// Parole vuote delle lingue più presenti: non servono come ricerche correlate.
/// Valore del campo kind delle pagine dei pacchetti offline (Kiwix): con
/// kiwix.offline_mode la ricerca si limita a queste.
pub const OFFLINE_KIND: &str = "_offline";

pub(crate) const STOPWORDS: &[&str] = &[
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
    /// Applica i pesi dei siti (falso solo per l'anteprima dell'amministrazione).
    pub use_boosts: bool,
    /// SafeSearch: esclude i siti per adulti.
    pub safe: bool,
    /// Scheda: tutti i risultati, immagini, notizie, video.
    pub vertical: Vertical,
    /// Ricerca semantica, se il modello è disponibile.
    pub semantic: bool,
    /// Lingua dell'interfaccia: fra le traduzioni della stessa pagina si preferisce questa.
    pub ui_lang: Option<String>,
    /// Profilo di ordinamento scelto per questa ricerca (filtri, pesi, valori cambiati).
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
    /// HTML già sicuro: testo escapato con i termini in <b>.
    pub snippet_html: String,
    pub lang: String,
    /// Data di pubblicazione dichiarata dalla pagina (secondi Unix).
    pub published: Option<i64>,
    pub score: f32,
    pub pagerank: f64,
    /// Dati strutturati per il risultato arricchito.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rich: Option<crate::parse::Rich>,
    /// Altre pagine dello stesso sito, sotto il primo risultato.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub sitelinks: Vec<Sitelink>,
    /// Miniatura (notizie e video), servita dal nostro server.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
    /// Tracker di terze parti distinti della pagina, se si sa.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trackers: Option<i64>,
    /// Punteggio di qualità del testo (da 0 a 5), se calcolato.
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
    /// Nessun documento con tutte le parole: risultati con solo alcune.
    pub partial: bool,
    /// Lingue e siti più presenti fra i candidati, per affinare la ricerca.
    pub facet_langs: Vec<(String, usize)>,
    pub facet_sites: Vec<(String, usize)>,
    pub related: Vec<String>,
    /// Risposta immediata (calcolo, conversione, ora).
    pub answer: Option<crate::answers::Answer>,
    /// Scheda informativa da Wikipedia.
    pub panel: Option<Panel>,
    /// Frase che risponde alla domanda.
    pub featured: Option<Featured>,
    /// «Le persone hanno chiesto anche».
    pub questions: Vec<Question>,
    /// Scheda Immagini.
    pub images: Vec<ImageHit>,
    /// La ricerca semantica ha contribuito all'ordine.
    pub semantic: bool,
    /// Nessuna pagina con le parole: risultati affini per significato.
    pub semantic_only: bool,
    /// Il reranker ha riordinato i primi risultati.
    pub reranked: bool,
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

/// Parole dell'indice: termine → documenti, per lunghezza, in ordine alfabetico.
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
    /// Le stesse cifre per le sole pagine dei pacchetti offline (modalità offline).
    pub offline: OfflineStats,
}

/// Pagine, siti e lingue delle pagine dei pacchetti offline nell'indice.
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
    /// Tracker di terze parti; assente negli indici costruiti prima del conteggio.
    trackers: Option<Field>,
}

pub struct Engine {
    /// Cartella dei dati (quella che contiene l'indice), per i modelli.
    data: std::path::PathBuf,
    index: Index,
    reader: IndexReader,
    f: Fields,
    stems: Vec<(String, Field)>,
    /// Vocabolario per "Forse cercavi" e completamento, pronto poco dopo l'apertura.
    vocab: Arc<std::sync::OnceLock<Vocab>>,
    /// Statistiche per sito, calcolate alla prima richiesta.
    site_stats: std::sync::OnceLock<HashMap<String, sites::SiteIndexStats>>,
    stats: Stats,
    /// Pesi dei siti, sostituibili mentre il server gira.
    boosts: RwLock<Arc<Boosts>>,
    /// Modello e vettori delle pagine, se disponibili.
    semantic: Option<Semantic>,
    /// Vettori delle immagini e modello per cercarle per contenuto, se accesi e disponibili.
    visual: Option<Visual>,
    /// Punteggi di qualità dei testi (data/quality.bin), se ci sono.
    quality: Option<quality::QualityIndex>,
    /// Archivio del crawler, da cui si legge il testo delle pagine.
    archive: crate::pagetext::Archive,
    /// Indice costruito prima che il testo restasse solo nell'archivio: lo conserva ancora.
    text_stored: bool,
}

impl Engine {
    /// Pagine con il vettore semantico (0 se la ricerca semantica è spenta).
    pub fn semantic_vectors(&self) -> usize {
        self.semantic.as_ref().map_or(0, |s| s.vectors_len())
    }

    pub fn boosts(&self) -> Arc<Boosts> {
        self.boosts.read().unwrap().clone()
    }

    pub fn set_boosts(&self, b: Boosts) {
        *self.boosts.write().unwrap() = Arc::new(b);
    }

    /// Statistiche dell'indice (il vocabolario conta 0 finché non è pronto).
    pub fn stats(&self) -> Stats {
        let mut s = self.stats.clone();
        s.vocabulary = self.vocab().map_or(0, |v| v.map.len());
        s
    }

    pub(crate) fn vocab(&self) -> Option<&Vocab> {
        self.vocab.get()
    }

    /// Token di ricerca di un testo (minuscole, senza accenti).
    pub fn tokens(&self, s: &str) -> Vec<String> {
        self.analyze(WORDS, s)
    }

    pub(crate) fn analyze(&self, analyzer: &str, s: &str) -> Vec<String> {
        text::analyze(&self.index, analyzer, s)
    }
}

/// Numero di pezzi del percorso di un indirizzo: /a/b → 2.
pub(crate) fn docs_depth(url: &str) -> usize {
    url::Url::parse(url).ok().and_then(|u| u.path_segments().map(|s| s.filter(|x| !x.is_empty()).count())).unwrap_or(0)
}
