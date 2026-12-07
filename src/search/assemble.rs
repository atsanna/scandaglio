// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Dai documenti trovati alla pagina dei risultati: varietà dei siti, filtri, snippet, ricerche correlate.

use super::{Engine, Hit, Results, SearchOptions, STOPWORDS};
use crate::pagetext::PageText;
use crate::text::WORDS;
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use tantivy::query::Query;
use tantivy::schema::{Field, Value};
use tantivy::snippet::SnippetGenerator;
use tantivy::{DocAddress, Searcher, TantivyDocument};
use unicode_segmentation::UnicodeSegmentation;

impl Engine {
    /// Una sola pagina per gruppo di traduzioni: quella nella lingua preferita
    /// (risultati, poi interfaccia) se c'è, altrimenti la meglio piazzata, al
    /// posto della prima del gruppo.
    fn collapse_translations(&self, searcher: &Searcher, top: Vec<(f32, DocAddress)>, o: &SearchOptions) -> Vec<(f32, DocAddress)> {
        let pref = o.pref_lang.as_deref().or(o.ui_lang.as_deref()).unwrap_or("");
        let mut kept: Vec<(f32, DocAddress, String)> = Vec::with_capacity(top.len());
        let mut by_key: HashMap<String, usize> = HashMap::new();
        for (score, addr) in top {
            let Ok(doc) = searcher.doc::<TantivyDocument>(addr) else { continue };
            let get = |f: Field| doc.get_first(f).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let lang = get(self.f.lang);
            let Some(key) = super::translations::translation_key(&get(self.f.url)) else {
                kept.push((score, addr, lang));
                continue;
            };
            match by_key.get(&key) {
                Some(&i) => {
                    if kept[i].2 != pref && lang == pref {
                        kept[i] = (kept[i].0, addr, lang);
                    }
                }
                None => {
                    by_key.insert(key, kept.len());
                    kept.push((score, addr, lang));
                }
            }
        }
        kept.into_iter().map(|(s, a, _)| (s, a)).collect()
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn assemble(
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
        let top = if crate::config::current().search.collapse_translations { self.collapse_translations(searcher, top, o) } else { top };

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
            if *n <= crate::config::current().search.max_results_per_site { first.push((score, addr)) } else { rest.push((score, addr)) }
            docs.insert(addr, doc);
        }
        first.extend(rest);

        // Sitelink: sotto un primo risultato che è la pagina principale di un sito,
        // le altre sue pagine pertinenti (tolte dal resto dell'elenco).
        let mut sitelinks = Vec::new();
        if page == 1 && !first.is_empty() && o.vertical == super::Vertical::All {
            let d0 = &docs[&first[0].1];
            let host0 = d0.get_first(self.f.host).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let url0 = d0.get_first(self.f.url).and_then(|v| v.as_str()).unwrap_or("");
            if super::docs_depth(url0) <= 1 {
                let mut keep = vec![first[0]];
                for item in first.iter().skip(1) {
                    let d = &docs[&item.1];
                    let same = d.get_first(self.f.host).and_then(|v| v.as_str()) == Some(host0.as_str());
                    let title0 = super::extras::short_title(d0.get_first(self.f.title).and_then(|v| v.as_str()).unwrap_or(""));
                    let t = super::extras::sitelink_title(d.get_first(self.f.title).and_then(|v| v.as_str()).unwrap_or(""), &title0);
                    let dup = t == title0 || sitelinks.iter().any(|s: &super::Sitelink| s.title == t);
                    if same && sitelinks.len() < 4 && !dup && !t.is_empty() {
                        let u = d.get_first(self.f.url).and_then(|v| v.as_str()).unwrap_or("");
                        sitelinks.push(super::Sitelink { title: t, url: u.to_string() });
                    } else {
                        keep.push(*item);
                    }
                }
                if sitelinks.len() >= 2 { first = keep } else { sitelinks.clear() }
            }
        }
        if o.vertical == super::Vertical::Images {
            let all: Vec<&TantivyDocument> = first.iter().map(|(_, a)| &docs[a]).collect();
            res.images = self.image_hits(query_words, &all);
        }
        // Testo delle sole pagine che lo usano (estratti dei risultati mostrati,
        // domande dai primi dieci, risposta in evidenza dai primi tre), letto
        // dall'archivio tutto insieme: l'indice non lo conserva.
        let with_extras = page == 1 && !query_words.is_empty() && o.vertical == super::Vertical::All;
        let mut need: Vec<DocAddress> = first.iter().skip((page - 1) * per_page).take(per_page).map(|(_, a)| *a).collect();
        if with_extras {
            for (_, a) in first.iter().take(10) {
                if !need.contains(a) {
                    need.push(*a);
                }
            }
        }
        let texts: HashMap<DocAddress, PageText> = {
            let ds: Vec<&TantivyDocument> = need.iter().map(|a| &docs[a]).collect();
            need.iter().copied().zip(self.texts_of(&ds)).collect()
        };
        let empty = PageText::default();
        let text_of = |a: &DocAddress| texts.get(a).unwrap_or(&empty);
        if with_extras {
            let top: Vec<(&TantivyDocument, &PageText)> = first.iter().take(10).map(|(_, a)| (&docs[a], text_of(a))).collect();
            res.questions = self.questions(&res.query, &top);
        }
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
                    let df = self.vocab().and_then(|v| v.map.get(&folded)).copied().unwrap_or(0) as f64;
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

        // Snippet in evidenza: solo per le domande, dai primi tre risultati.
        if with_extras && super::featured::is_question(&res.query) {
            let text = |a: &DocAddress, f: Field| docs[a].get_first(f).and_then(|v| v.as_str()).unwrap_or("").to_string();
            let top: Vec<(String, String, String, String)> = first
                .iter()
                .take(3)
                .map(|(_, a)| (text_of(a).body.clone(), text(a, self.f.url), text(a, self.f.title), text(a, self.f.host)))
                .collect();
            res.featured = self.featured(query_words, &top);
        }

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
            let body = &text_of(&addr).body;
            let snippet_html = match snippets.as_ref().map(|g| g.snippet(body)) {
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
                rich: self.rich_of(doc).filter(|r| !r.is_empty()),
                sitelinks: if res.hits.is_empty() { std::mem::take(&mut sitelinks) } else { vec![] },
                thumb: if o.vertical == super::Vertical::All { None } else {
                    self.thumb_path(doc, doc.get_first(self.f.id).and_then(|v| v.as_u64()).unwrap_or(0))
                },
                trackers: self.f.trackers.and_then(|f| doc.get_first(f)).and_then(|v| v.as_i64()).filter(|n| *n >= 0),
                quality: self.quality_of(doc.get_first(self.f.id).and_then(|v| v.as_u64()).unwrap_or(0)),
            });
        }
        Ok(())
    }
}

pub(crate) fn percent_decode(s: &str) -> String {
    url::form_urlencoded::parse(format!("x={}", s.replace('+', "%2B")).as_bytes())
        .next()
        .map(|(_, v)| v.into_owned())
        .unwrap_or_else(|| s.to_string())
}
