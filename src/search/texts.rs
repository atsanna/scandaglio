// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Text of the documents found: from the crawler's store (one query for all
//! the pages needed) or, in indexes built earlier, from the index itself.

use super::Engine;
use crate::pagetext::PageText;
use tantivy::schema::Value;
use tantivy::TantivyDocument;

impl Engine {
    /// Inner headings and text of these documents, in the same order. A page
    /// no longer in the store has an empty text (snippets then use the
    /// description).
    pub(crate) fn texts_of(&self, docs: &[&TantivyDocument]) -> Vec<PageText> {
        let get = |d: &TantivyDocument, f| d.get_first(f).and_then(|v| v.as_str()).unwrap_or("").to_string();
        if self.text_stored {
            return docs
                .iter()
                .map(|d| PageText {
                    headings: get(d, self.f.headings),
                    body: get(d, self.f.body),
                    fetched: d.get_first(self.f.fetched).and_then(|v| v.as_i64()).unwrap_or(0),
                })
                .collect();
        }
        let ids: Vec<u64> = docs.iter().map(|d| self.doc_id_of(d)).collect();
        let found = self.archive.texts(&ids).unwrap_or_else(|e| {
            tracing::warn!("page texts from the store: {e:#}");
            Default::default()
        });
        ids.iter().map(|id| found.get(id).cloned().unwrap_or_default()).collect()
    }

    /// Like `texts_of`, for a single document; None if the store doesn't have the page.
    pub(crate) fn text_of(&self, doc: &TantivyDocument) -> Option<PageText> {
        if self.text_stored {
            return self.texts_of(&[doc]).pop();
        }
        match self.archive.text(self.doc_id_of(doc)) {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!("page text from the store: {e:#}");
                None
            }
        }
    }

    fn doc_id_of(&self, d: &TantivyDocument) -> u64 {
        d.get_first(self.f.id).and_then(|v| v.as_u64()).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::super::SearchOptions;
    use super::*;
    use tantivy::schema::{FieldType, Schema};
    use tantivy::Index;

    fn temp(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("scandaglio-texts-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn opts() -> SearchOptions {
        SearchOptions { semantic: false, ..Default::default() }
    }

    /// Store with three pages; the word "ornitorinco" is only in the text of
    /// the first one, never in the title or description.
    fn archive(dir: &std::path::Path) {
        let c = crate::store::open(&dir.join("crawl.db")).unwrap();
        let filler = |seed: &str| (0..80).map(|i| format!("{seed}{i}")).collect::<Vec<_>>().join(" ");
        let pages = [
            (1, "a.it", "Animali strani", "Una guida.", format!("{} L'ornitorinco depone le uova pur essendo un mammifero.\n{}", filler("alfa"), filler("beta"))),
            (2, "b.it", "Ricette", "Cucina di casa.", format!("La pasta al forno si prepara così. {}", filler("gamma"))),
            (3, "c.it", "Montagne", "Sentieri.", format!("Il sentiero sale al rifugio. {}", filler("delta"))),
        ];
        for (id, host, title, desc, body) in pages {
            let url = format!("https://{host}/pagina");
            c.execute("INSERT INTO urls(id, url, host, depth, status) VALUES (?1, ?2, ?3, 0, 1)", rusqlite::params![id, url, host]).unwrap();
            c.execute(
                "INSERT INTO pages(url_id, final_url, title, description, headings, body, lang, simhash, http_status, fetched_at, body_z)
                 VALUES (?1, ?2, ?3, ?4, 'Domande · Dove vive?', '', 'it', ?5, 200, 100, ?6)",
                rusqlite::params![id, url, title, desc, crate::text::simhash(&body) as i64, crate::store::pack(&body)],
            )
            .unwrap();
        }
    }

    /// The new index searches the text without storing it: snippets, cached copy
    /// and similar pages read it from the store.
    #[test]
    fn snippets_and_cached_copy_from_store() {
        let dir = temp("nuovo");
        archive(&dir);
        crate::index::build(&dir).unwrap();
        let e = Engine::open(&dir.join("index")).unwrap();
        assert!(!e.text_stored);
        // The text is not in the index's stored documents.
        let searcher = e.reader.searcher();
        let (_, doc) = e.find(&searcher, 1).unwrap().unwrap();
        assert!(doc.get_first(e.f.body).is_none() && doc.get_first(e.f.headings).is_none());
        // Found by a word that is only in the text, with the highlighted snippet taken from the store.
        let r = e.search("ornitorinco", &opts()).unwrap();
        assert_eq!(r.hits.len(), 1);
        assert!(r.hits[0].snippet_html.contains("<b>ornitorinco</b>"), "{}", r.hits[0].snippet_html);
        // Cached copy: full text, line breaks included, and fetch date from the store.
        let c = e.cached(1).unwrap().unwrap();
        assert!(c.body.contains("depone le uova") && c.body.contains('\n'));
        assert_eq!((c.title.as_str(), c.fetched), ("Animali strani", 100));
        // Similar pages: the store's text goes into the content search.
        assert!(e.similar(1, &opts()).unwrap().is_some());

        // Page refetched after indexing: the cached copy shows the new text.
        let conn = crate::store::open(&dir.join("crawl.db")).unwrap();
        conn.execute("UPDATE pages SET body_z = ?1, fetched_at = 200 WHERE url_id = 1", [crate::store::pack("Testo riscaricato.")]).unwrap();
        let c = e.cached(1).unwrap().unwrap();
        assert_eq!((c.body.as_str(), c.fetched), ("Testo riscaricato.", 200));
        // Page gone from the store but still in the index: the description remains,
        // as snippet and as cached copy.
        conn.execute("DELETE FROM pages WHERE url_id = 1", []).unwrap();
        let r = e.search("ornitorinco", &opts()).unwrap();
        assert_eq!(r.hits[0].snippet_html, "Una guida.");
        assert_eq!(e.cached(1).unwrap().unwrap().body, "Una guida.");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// An index built earlier (with stored text) works as always, even without
    /// a store next to it.
    #[test]
    fn old_index_with_stored_text() {
        let dir = temp("vecchio");
        let new = crate::index::schema();
        let mut sb = Schema::builder();
        for (_, entry) in new.fields() {
            match (entry.name(), entry.field_type()) {
                ("body" | "headings", FieldType::Str(o)) => {
                    sb.add_text_field(entry.name(), o.clone().set_stored());
                }
                _ => {
                    sb.add_field(entry.clone());
                }
            }
        }
        let schema = sb.build();
        assert!(crate::pagetext::text_stored(&schema) && !crate::pagetext::text_stored(&new));
        let idx = dir.join("index");
        std::fs::create_dir_all(&idx).unwrap();
        let index = Index::create_in_dir(&idx, schema.clone()).unwrap();
        crate::text::register_tokenizers(&index);
        let mut w = index.writer::<TantivyDocument>(50_000_000).unwrap();
        let f = |n: &str| schema.get_field(n).unwrap();
        let mut d = TantivyDocument::default();
        d.add_u64(f("id"), 7);
        d.add_text(f("url"), "https://a.it/");
        d.add_text(f("host"), "a.it");
        d.add_text(f("lang"), "it");
        d.add_text(f("title"), "Animali");
        d.add_text(f("description"), "Una guida.");
        d.add_text(f("body"), "L'ornitorinco depone le uova.");
        d.add_f64(f("pagerank"), 1.0);
        d.add_f64(f("quality"), 1.0);
        d.add_i64(f("fetched"), 5);
        w.add_document(d).unwrap();
        w.commit().unwrap();
        let e = Engine::open(&idx).unwrap();
        assert!(e.text_stored);
        let r = e.search("ornitorinco", &opts()).unwrap();
        assert!(r.hits[0].snippet_html.contains("<b>ornitorinco</b>"));
        let c = e.cached(7).unwrap().unwrap();
        assert_eq!((c.body.as_str(), c.fetched), ("L'ornitorinco depone le uova.", 5));
        let _ = std::fs::remove_dir_all(dir);
    }
}
