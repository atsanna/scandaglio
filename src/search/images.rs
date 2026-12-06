//! Scheda Immagini e miniature: le immagini delle pagine trovate il cui testo
//! alternativo contiene le parole cercate (e, se accese, quelle trovate per
//! contenuto: visual.rs); l'indirizzo d'origine di un'immagine si ricava solo
//! dall'indice (mai da un indirizzo arbitrario).

use super::Engine;
use crate::parse::Image;
use serde::Serialize;
use tantivy::schema::Value;
use tantivy::TantivyDocument;

#[derive(Serialize, Clone, Debug)]
pub struct ImageHit {
    /// Per la miniatura: /img?d={doc}&k={k}, con k la posizione fra le
    /// immagini della pagina ("0", "1"…) o "og" per l'anteprima.
    pub doc: u64,
    pub k: String,
    pub alt: String,
    pub page_url: String,
    pub page_title: String,
    pub host: String,
    /// Indirizzo dell'immagine senza parametri: la stessa foto compare una volta sola.
    #[serde(skip)]
    pub(crate) key: String,
}

/// Chiave di un'immagine per riconoscere i doppioni: l'indirizzo senza parametri.
pub(crate) fn dedup_key(url: &str) -> String {
    url.split('?').next().unwrap_or(url).to_string()
}

impl Engine {
    pub(crate) fn images_of(&self, d: &TantivyDocument) -> Vec<Image> {
        d.get_first(self.f.images).and_then(|v| v.as_str()).and_then(|s| serde_json::from_str(s).ok()).unwrap_or_default()
    }

    pub(crate) fn image_hits(&self, words: &[String], docs: &[&TantivyDocument]) -> Vec<ImageHit> {
        let terms: Vec<String> = words.iter().flat_map(|w| self.tokens(w)).collect();
        let mut out = Vec::new();
        // La stessa foto usata da più pagine compare una volta sola.
        let mut seen: std::collections::HashSet<String> = std::collections::HashSet::new();
        let max = crate::config::current().search.max_images;
        for d in docs {
            let get = |f| d.get_first(f).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let id = d.get_first(self.f.id).and_then(|v| v.as_u64()).unwrap_or(0);
            for (n, img) in self.images_of(d).into_iter().enumerate() {
                let alt_toks = self.tokens(&img.alt);
                let key = dedup_key(&img.url);
                if terms.iter().any(|t| alt_toks.contains(t)) && seen.insert(key.clone()) {
                    out.push(ImageHit { doc: id, k: n.to_string(), alt: img.alt, page_url: get(self.f.url), page_title: get(self.f.title), host: get(self.f.host), key });
                    if out.len() >= max {
                        return out;
                    }
                }
            }
        }
        out
    }

    /// Indirizzo d'origine di un'immagine dell'indice: "og" anteprima, "v" video, numero = n-esima.
    pub fn image_source(&self, id: u64, key: &str) -> Option<String> {
        let searcher = self.reader.searcher();
        let (_, d) = self.find(&searcher, id).ok()??;
        let url = match key {
            "og" => d.get_first(self.f.og_image).and_then(|v| v.as_str()).map(String::from),
            "v" => self.rich_of(&d).and_then(|r| r.video_thumb),
            n => self.images_of(&d).into_iter().nth(n.parse().ok()?).map(|i| i.url),
        }?;
        // Anche le immagini dei pacchetti Kiwix, servite dal file ZIM (/offline/…).
        (url.starts_with("http://") || url.starts_with("https://") || url.starts_with("/offline/")).then_some(url)
    }

    /// Miniatura della pagina con questo id, se ha un'immagine (per le fonti della panoramica AI).
    pub fn thumb_of(&self, id: u64) -> Option<String> {
        let searcher = self.reader.searcher();
        let (_, d) = self.find(&searcher, id).ok()??;
        self.thumb_path(&d, id)
    }

    /// Percorso della miniatura per i risultati di notizie e video, se c'è un'immagine.
    pub(crate) fn thumb_path(&self, d: &TantivyDocument, id: u64) -> Option<String> {
        if self.rich_of(d).is_some_and(|r| r.video_thumb.is_some()) {
            return Some(format!("/img?d={id}&k=v"));
        }
        let og = d.get_first(self.f.og_image).and_then(|v| v.as_str()).unwrap_or("");
        (!og.is_empty()).then(|| format!("/img?d={id}&k=og"))
    }
}
