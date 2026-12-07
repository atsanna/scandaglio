// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Esecuzione: ranking, ricerca, pagine simili, copia cache.

use super::query::ParsedQuery;
use super::{Boosts, Cached, Engine, Results, SearchOptions};
use crate::text;
use anyhow::Result;
use std::time::Instant;
use tantivy::collector::{Count, TopDocs};
use tantivy::query::{BooleanQuery, MoreLikeThisQuery, Occur, Query, TermQuery};
use tantivy::schema::{Field, IndexRecordOption, OwnedValue, Value};
use tantivy::{DocAddress, DocId, Document, Score, Searcher, SegmentReader, TantivyDocument, Term};

/// Pesi dei siti applicati ai candidati già trovati: si guarda il sito solo
/// delle pagine candidate (al massimo search.max_candidates), poi si riordina.
/// I siti esclusi sono già tolti dalla query (build.rs).
fn apply_site_weights(searcher: &Searcher, boosts: &Boosts, top: &mut Vec<(f32, DocAddress)>) {
    let mut name = String::new();
    for (score, a) in top.iter_mut() {
        let Ok(Some(col)) = searcher.segment_reader(a.segment_ord).fast_fields().str("host") else { continue };
        let Some(ord) = col.ords().first(a.doc_id) else { continue };
        name.clear();
        if col.ord_to_str(ord, &mut name).is_ok() {
            *score *= boosts.weight_for(&name);
        }
    }
    top.retain(|(s, _)| *s > 0.0);
    top.sort_by(|a, b| b.0.total_cmp(&a.0));
}

impl Engine {
    pub(crate) fn run(
        &self,
        searcher: &Searcher,
        query: &dyn Query,
        o: &SearchOptions,
    ) -> Result<(Vec<(f32, DocAddress)>, usize)> {
        let pref = o.pref_lang.as_deref().map(text::lang_code).unwrap_or(0);
        let boosts = Some(self.boosts()).filter(|b| o.use_boosts && !b.is_empty());
        let now = chrono::Utc::now().timestamp();
        let cfg = crate::config::current();
        let s = cfg.search.clone();
        // Spinta delle pagine recenti: nella scheda Notizie, o ovunque se
        // search.freshness_all_tabs (per esempio dal profilo «Notizie recenti»).
        let news = o.vertical == super::Vertical::News || s.freshness_all_tabs;
        // Qualità dei testi (search.quality_weight): un byte di rapporto per documento, fattore da tabella.
        let qual_map = (s.quality_weight > 0.0).then(|| self.quality_segments(searcher)).flatten().map(|m| (m, crate::quality::factor_table(s.quality_weight)));
        let collector = TopDocs::with_limit(s.max_candidates.max(10)).tweak_score(move |seg: &SegmentReader| {
            let pr = seg.fast_fields().f64("pagerank").unwrap().first_or_default_col(1.0);
            let depth = seg.fast_fields().u64("depth").unwrap().first_or_default_col(0);
            let lang = seg.fast_fields().u64("lang_code").unwrap().first_or_default_col(0);
            let quality = seg.fast_fields().f64("quality").ok().map(|c| c.first_or_default_col(1.0));
            // Tracker di terze parti (search.tracker_weight); negli indici senza il campo, nessun effetto.
            let trackers = (s.tracker_weight > 0.0).then(|| seg.fast_fields().i64("trackers").ok().map(|c| c.first_or_default_col(-1))).flatten();
            let qual = qual_map.as_ref().and_then(|(m, t)| Some((m.get(&seg.segment_id())?.clone(), *t)));
            // Notizie: più è recente, più conta (search.news_freshness_*).
            let dates = news.then(|| seg.fast_fields().i64("date").ok().map(|c| c.first_or_default_col(0))).flatten();
            let s = s.clone();
            move |doc: DocId, score: Score| {
                let p = pr.get_val(doc);
                let d = depth.get_val(doc);
                let lang_boost = if pref != 0 && lang.get_val(doc) == pref { s.pref_lang_boost } else { 1.0 };
                let q = quality.as_ref().map_or(1.0, |c| c.get_val(doc)) as f32;
                let tr = trackers.as_ref().map_or(1.0, |c| crate::trackers::factor(s.tracker_weight, c.get_val(doc)));
                let ql = qual.as_ref().map_or(1.0, |(b, t)| b.get(doc as usize).map_or(1.0, |x| t[*x as usize]));
                let fresh = dates.as_ref().map_or(1.0, |c| {
                    let age_days = ((now - c.get_val(doc)).max(0) as f32) / 86_400.0;
                    1.0 + s.news_freshness_boost * (-age_days / s.news_freshness_days.max(0.1)).exp()
                });
                score * (1.0 + s.pagerank_weight * (1.0 + p).ln() as f32) / (1.0 + s.depth_penalty * d as f32) * lang_boost * q * fresh * tr * ql
            }
        });
        let (mut top, count) = searcher.search(query, &(collector, Count))?;
        if let Some(b) = &boosts {
            apply_site_weights(searcher, b, &mut top);
        }
        // Pesi dei siti del profilo di ordinamento, dopo quelli dell'amministrazione.
        if let Some(p) = o.profile.as_ref().filter(|p| !p.boosts.is_empty()) {
            apply_site_weights(searcher, &p.boosts, &mut top);
        }
        Ok((top, count))
    }

    /// Ricerca. Con un profilo di ordinamento, per tutta la ricerca (e solo su
    /// questo thread) vale la configurazione con i valori cambiati dal profilo.
    pub fn search(&self, q: &str, o: &SearchOptions) -> Result<Results> {
        let _scope = o.profile.as_ref().and_then(|p| p.config.clone()).map(crate::config::scoped);
        self.search_now(q, o)
    }

    fn search_now(&self, q: &str, o: &SearchOptions) -> Result<Results> {
        let start = Instant::now();
        let pq = ParsedQuery::parse(q);
        // Scheda Immagini con la ricerca per contenuto: il vettore della ricerca si
        // calcola su un altro thread mentre si cerca per testo.
        let visual = self.visual_wanted(o).then(|| pq.words().join(" ")).filter(|t| !t.trim().is_empty());
        match visual {
            Some(text) => std::thread::scope(|s| {
                let pre = s.spawn(|| self.visual_query(&text));
                self.search_with(q, &pq, o, start, Some(Box::new(move || pre.join().ok().flatten())))
            }),
            None => self.search_with(q, &pq, o, start, None),
        }
    }

    fn search_with(&self, q: &str, pq: &ParsedQuery, o: &SearchOptions, start: Instant, visual: Option<super::visual::Pending<'_>>) -> Result<Results> {
        let searcher = self.reader.searcher();
        let mut res = Results { query: q.to_string(), page: o.page.max(1), per_page: o.per_page, ..Default::default() };
        if res.page == 1 && o.vertical == super::Vertical::All {
            res.answer = crate::answers::answer(q);
        }
        let Some(mut query) = self.build_query(&pq, o, true) else {
            return Ok(res);
        };
        let (mut top, mut total) = self.run(&searcher, &*query, o)?;
        // Senza risultati con tutte le parole, quelli con alcune; non per le immagini,
        // dove una parola comune («inferiore» di «Nocera Inferiore») porterebbe
        // didascalie di tutt'altro.
        if total == 0 && pq.groups.len() >= 2 && !o.verbatim && o.vertical != super::Vertical::Images {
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
        if total < 5 && !o.verbatim && res.answer.is_none() {
            res.suggestion = self.suggest(q, &pq);
        }
        // Ricerca semantica: riordino per significato; sulle ricerche semplici,
        // anche pagine affini che non contengono le parole.
        if o.semantic && !o.verbatim && crate::config::current().semantic.enabled {
            let plain = pq.is_plain() && o.vertical == super::Vertical::All && o.lang.is_none() && o.since.is_none();
            let mut added = self.semantic_rerank(&searcher, q, &mut top, plain, o.safe);
            // Le pagine affini senza le parole non sono passate dai filtri del profilo: si controllano ora.
            if let Some(p) = o.profile.as_ref().filter(|p| added > 0 && p.profile.has_filters()) {
                added = added.saturating_sub(self.drop_unmatched(&searcher, &mut top, &p.profile));
            }
            res.semantic = self.semantic.is_some();
            if added > 0 && total == 0 {
                res.semantic_only = true;
                res.partial = false;
            }
            total += added;
        }
        // Reranker: il cross-encoder rilegge i primi candidati. Le pagine dei
        // risultati che li mostrano lo usano tutte, così l'ordine è lo stesso.
        if o.vertical == super::Vertical::All && (res.page - 1) * o.per_page.clamp(5, 50) < crate::config::current().rerank.top_n {
            res.reranked = self.cross_rerank(&searcher, &super::rerank::model_query(q, &pq), &mut top);
        }
        let words: Vec<String> = pq.words().iter().map(|w| w.to_lowercase()).collect();
        self.assemble(&searcher, top, total, Some(&*query), &words, o, &mut res)?;
        if let Some(pending) = visual {
            let text_hits = std::mem::take(&mut res.images);
            res.images = self.visual_images(&searcher, &pq, o, text_hits, pending());
        }
        if res.page == 1 && o.vertical == super::Vertical::All {
            res.panel = self.panel(q, o.pref_lang.as_deref());
        }
        res.took_ms = start.elapsed().as_secs_f64() * 1000.0;
        Ok(res)
    }

    pub(crate) fn find(&self, searcher: &Searcher, id: u64) -> Result<Option<(DocAddress, TantivyDocument)>> {
        let q = TermQuery::new(Term::from_field_u64(self.f.id, id), IndexRecordOption::Basic);
        let top = searcher.search(&q, &TopDocs::with_limit(1).order_by_score())?;
        match top.first() {
            Some((_, addr)) => Ok(Some((*addr, searcher.doc(*addr)?))),
            None => Ok(None),
        }
    }

    /// Pagine simili a una pagina dell'indice (per contenuto).
    pub fn similar(&self, id: u64, o: &SearchOptions) -> Result<Option<(String, Results)>> {
        let _scope = o.profile.as_ref().and_then(|p| p.config.clone()).map(crate::config::scoped);
        let start = Instant::now();
        let searcher = self.reader.searcher();
        let Some((_, doc)) = self.find(&searcher, id)? else { return Ok(None) };
        let title = doc.get_first(self.f.title).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let ndocs = searcher.num_docs();
        // I campi conservati del documento, più titoli interni e testo che
        // l'indice non conserva più: si leggono dall'archivio.
        let mut fields: Vec<(Field, Vec<OwnedValue>)> =
            doc.get_sorted_field_values().into_iter().map(|(f, vs)| (f, vs.into_iter().map(OwnedValue::from).collect())).collect();
        if !self.text_stored
            && let Some(t) = self.text_of(&doc)
        {
            fields.push((self.f.headings, vec![OwnedValue::Str(t.headings)]));
            fields.push((self.f.body, vec![OwnedValue::Str(t.body)]));
        }
        let mlt = MoreLikeThisQuery::builder()
            .with_min_doc_frequency(2)
            .with_max_doc_frequency((ndocs / 8).max(3))
            .with_min_term_frequency(2)
            .with_max_query_terms(30)
            .with_min_word_length(3)
            .with_document_fields(fields);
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

    /// Copia del testo archiviato di una pagina dell'indice: titolo e date
    /// dall'indice, testo dall'archivio (dall'indice se è di quelli che lo
    /// conservano). Se l'archivio non ha più la pagina, resta la descrizione.
    pub fn cached(&self, id: u64) -> Result<Option<Cached>> {
        let searcher = self.reader.searcher();
        let Some((_, doc)) = self.find(&searcher, id)? else { return Ok(None) };
        let s = |f: Field| doc.get_first(f).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let published = doc.get_first(self.f.published).and_then(|v| v.as_i64()).unwrap_or(0);
        let fetched = doc.get_first(self.f.fetched).and_then(|v| v.as_i64()).unwrap_or(0);
        let (body, fetched) = match self.text_of(&doc) {
            // Una pagina riscaricata dopo l'indice: testo e data sono quelli nuovi.
            Some(t) => (t.body, if t.fetched > 0 { t.fetched } else { fetched }),
            None => (s(self.f.description), fetched),
        };
        Ok(Some(Cached {
            url: s(self.f.url),
            title: s(self.f.title),
            body,
            lang: s(self.f.lang),
            fetched,
            published: (published > 0).then_some(published),
        }))
    }
}
