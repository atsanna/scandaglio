// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Ricerca delle pagine di un sito per indirizzo, senza ordinamento: serve a
//! controllare che i risultati attesi della valutazione siano nell'indice.

use super::Engine;
use anyhow::Result;
use tantivy::collector::{Count, TopDocs};
use tantivy::query::TermQuery;
use tantivy::schema::{IndexRecordOption, Value};
use tantivy::{TantivyDocument, Term};

impl Engine {
    /// Pagine del sito `host` (sottodomini compresi, «www.» o no): quante sono
    /// in tutto e i loro indirizzi, al massimo `limit`.
    pub fn site_urls(&self, host: &str, limit: usize) -> Result<(usize, Vec<String>)> {
        let searcher = self.reader.searcher();
        let host = host.trim().to_lowercase();
        let q = TermQuery::new(Term::from_field_text(self.f.host_suffix, &host), IndexRecordOption::Basic);
        let (top, count) = searcher.search(&q, &(TopDocs::with_limit(limit.max(1)).order_by_score(), Count))?;
        let mut urls = Vec::with_capacity(top.len().min(limit));
        for (_, addr) in top.into_iter().take(limit) {
            let doc: TantivyDocument = searcher.doc(addr)?;
            if let Some(u) = doc.get_first(self.f.url).and_then(|v| v.as_str()) {
                urls.push(u.to_string());
            }
        }
        Ok((count, urls))
    }
}
