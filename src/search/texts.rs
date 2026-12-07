// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Testo dei documenti trovati: dall'archivio del crawler (una query per tutte
//! le pagine che servono) o, negli indici costruiti prima, dall'indice stesso.

use super::Engine;
use crate::pagetext::PageText;
use tantivy::schema::Value;
use tantivy::TantivyDocument;

impl Engine {
    /// Titoli interni e testo di questi documenti, nello stesso ordine. Una
    /// pagina che l'archivio non ha più ha il testo vuoto (gli estratti usano
    /// allora la descrizione).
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
            tracing::warn!("testo delle pagine dall'archivio: {e:#}");
            Default::default()
        });
        ids.iter().map(|id| found.get(id).cloned().unwrap_or_default()).collect()
    }

    /// Come `texts_of`, per un documento solo; None se l'archivio non ha la pagina.
    pub(crate) fn text_of(&self, doc: &TantivyDocument) -> Option<PageText> {
        if self.text_stored {
            return self.texts_of(&[doc]).pop();
        }
        match self.archive.text(self.doc_id_of(doc)) {
            Ok(t) => t,
            Err(e) => {
                tracing::warn!("testo della pagina dall'archivio: {e:#}");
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

    /// Archivio di tre pagine; la parola «ornitorinco» è solo nel testo della
    /// prima, mai nel titolo o nella descrizione.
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

    /// L'indice nuovo cerca nel testo senza conservarlo: estratti, copia cache
    /// e pagine simili lo leggono dall'archivio.
    #[test]
    fn estratti_e_copia_cache_dall_archivio() {
        let dir = temp("nuovo");
        archive(&dir);
        crate::index::build(&dir).unwrap();
        let e = Engine::open(&dir.join("index")).unwrap();
        assert!(!e.text_stored);
        // Il testo non è nei documenti conservati dell'indice.
        let searcher = e.reader.searcher();
        let (_, doc) = e.find(&searcher, 1).unwrap().unwrap();
        assert!(doc.get_first(e.f.body).is_none() && doc.get_first(e.f.headings).is_none());
        // Trovata per una parola del solo testo, con l'estratto in evidenza preso dall'archivio.
        let r = e.search("ornitorinco", &opts()).unwrap();
        assert_eq!(r.hits.len(), 1);
        assert!(r.hits[0].snippet_html.contains("<b>ornitorinco</b>"), "{}", r.hits[0].snippet_html);
        // Copia cache: testo intero, righe comprese, e data di scaricamento dall'archivio.
        let c = e.cached(1).unwrap().unwrap();
        assert!(c.body.contains("depone le uova") && c.body.contains('\n'));
        assert_eq!((c.title.as_str(), c.fetched), ("Animali strani", 100));
        // Pagine simili: il testo dell'archivio entra nella ricerca per contenuto.
        assert!(e.similar(1, &opts()).unwrap().is_some());

        // Pagina riscaricata dopo l'indice: la copia cache mostra il testo nuovo.
        let conn = crate::store::open(&dir.join("crawl.db")).unwrap();
        conn.execute("UPDATE pages SET body_z = ?1, fetched_at = 200 WHERE url_id = 1", [crate::store::pack("Testo riscaricato.")]).unwrap();
        let c = e.cached(1).unwrap().unwrap();
        assert_eq!((c.body.as_str(), c.fetched), ("Testo riscaricato.", 200));
        // Pagina uscita dall'archivio ma ancora nell'indice: resta la descrizione,
        // come estratto e come copia cache.
        conn.execute("DELETE FROM pages WHERE url_id = 1", []).unwrap();
        let r = e.search("ornitorinco", &opts()).unwrap();
        assert_eq!(r.hits[0].snippet_html, "Una guida.");
        assert_eq!(e.cached(1).unwrap().unwrap().body, "Una guida.");
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Un indice costruito prima (testo conservato) funziona come sempre, anche
    /// senza archivio accanto.
    #[test]
    fn indice_di_prima_col_testo_conservato() {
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
