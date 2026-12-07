// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Filtri di un profilo di ordinamento come clausole della query tantivy: siti
//! (con i sottodomini), lingue, tipi di file e di pagina, età, parole
//! dell'indirizzo. I pesi stanno in run.rs, i valori cambiati nella
//! configurazione della ricerca (profiles::Active).

use super::Engine;
use crate::profiles::{rules, Profile};
use crate::text::WORDS;
use std::collections::HashSet;
use std::ops::Bound;
use tantivy::collector::DocSetCollector;
use tantivy::query::{BooleanQuery, Occur, Query, RangeQuery, TermQuery};
use tantivy::schema::{Field, IndexRecordOption};
use tantivy::{DocAddress, Searcher, Term};

type Clause = (Occur, Box<dyn Query>);

fn term(field: Field, v: &str) -> Box<dyn Query> {
    Box::new(TermQuery::new(Term::from_field_text(field, v), IndexRecordOption::Basic))
}

/// Almeno una delle query: una clausola Must (niente se l'elenco è vuoto).
fn any_of(qs: Vec<Box<dyn Query>>) -> Option<Clause> {
    match qs.len() {
        0 => None,
        1 => qs.into_iter().next().map(|q| (Occur::Must, q)),
        _ => Some((Occur::Must, Box::new(BooleanQuery::new(qs.into_iter().map(|q| (Occur::Should, q)).collect())))),
    }
}

impl Engine {
    /// Le parole di un pezzo d'indirizzo come le ha l'indice: una parola o una frase.
    fn path_query(&self, path: &str) -> Option<Box<dyn Query>> {
        let toks: Vec<String> = rules::path_words(path).iter().flat_map(|w| self.analyze(WORDS, w)).collect();
        match toks.len() {
            0 => None,
            1 => Some(term(self.f.url_words, &toks[0])),
            _ => Some(Self::phrase_q(self.f.url_words, &toks, 1.0)),
        }
    }

    /// Le clausole dei filtri del profilo, da aggiungere alla query.
    pub(crate) fn profile_clauses(&self, p: &Profile) -> Vec<Clause> {
        let f = &self.f;
        let mut out: Vec<Clause> = Vec::new();
        let lower = |v: &[String]| v.iter().map(|s| s.to_lowercase()).collect::<Vec<_>>();
        out.extend(any_of(p.sites.iter().map(|s| term(f.host_suffix, s)).collect()));
        out.extend(any_of(p.langs.iter().map(|s| term(f.lang, s)).collect()));
        out.extend(any_of(lower(&p.filetypes).iter().map(|s| term(f.filetype, s)).collect()));
        out.extend(any_of(lower(&p.kinds).iter().map(|s| term(f.kind, s)).collect()));
        out.extend(any_of(p.paths.iter().filter_map(|s| self.path_query(s)).collect()));
        for s in &p.exclude_sites {
            out.push((Occur::MustNot, term(f.host_suffix, s)));
        }
        for k in lower(&p.exclude_kinds) {
            out.push((Occur::MustNot, term(f.kind, &k)));
        }
        for q in p.exclude_paths.iter().filter_map(|s| self.path_query(s)) {
            out.push((Occur::MustNot, q));
        }
        if p.max_age_days > 0 {
            let since = chrono::Utc::now().timestamp() - p.max_age_days as i64 * 86_400;
            let lb = Bound::Included(Term::from_field_i64(f.date, since));
            out.push((Occur::Must, Box::new(RangeQuery::new(lb, Bound::Unbounded))));
        }
        out
    }

    /// Toglie da `top` le pagine che non passano i filtri del profilo (quelle
    /// aggiunte dalla ricerca semantica senza le parole); restituisce quante.
    pub(crate) fn drop_unmatched(&self, searcher: &Searcher, top: &mut Vec<(f32, DocAddress)>, p: &Profile) -> usize {
        let ids: Vec<Box<dyn Query>> = top
            .iter()
            .filter_map(|(_, a)| searcher.segment_reader(a.segment_ord).fast_fields().u64("id").ok()?.first(a.doc_id))
            .map(|id| Box::new(TermQuery::new(Term::from_field_u64(self.f.id, id), IndexRecordOption::Basic)) as Box<dyn Query>)
            .collect();
        let mut clauses: Vec<Clause> = vec![(Occur::Must, Box::new(BooleanQuery::new(ids.into_iter().map(|q| (Occur::Should, q)).collect())))];
        clauses.extend(self.profile_clauses(p));
        let Ok(keep) = searcher.search(&BooleanQuery::new(clauses), &DocSetCollector) else { return 0 };
        let keep: HashSet<DocAddress> = keep.into_iter().collect();
        let before = top.len();
        top.retain(|(_, a)| keep.contains(a));
        before - top.len()
    }
}

#[cfg(test)]
mod tests {
    use crate::profiles::{Active, Profile, SiteBoost};
    use crate::search::{Engine, SearchOptions};
    use std::sync::Arc;
    use tantivy::schema::Schema;
    use tantivy::{Index, TantivyDocument};

    /// Un piccolo indice: (sito, indirizzo, lingua, tipo di file, tipo di pagina, giorni fa).
    const PAGES: &[(&str, &str, &str, &str, &str, i64)] = &[
        ("www.esempio.it", "https://www.esempio.it/blog/gatti-neri", "it", "html", "", 2),
        ("negozio.it", "https://negozio.it/shop/gatti-di-peluche", "it", "html", "prodotto", 400),
        ("docs.esempio.org", "https://docs.esempio.org/manuale/gatti.pdf", "en", "pdf", "", 900),
        ("altro.it", "https://altro.it/news/sport/gatti-in-campo", "it", "html", "", 20),
    ];

    fn engine(tag: &str) -> (std::path::PathBuf, Engine) {
        let dir = std::env::temp_dir().join(format!("scandaglio-profilo-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let schema: Schema = crate::index::schema();
        let index = Index::create_in_dir(&dir, schema.clone()).unwrap();
        crate::text::register_tokenizers(&index);
        let mut w = index.writer::<TantivyDocument>(50_000_000).unwrap();
        let f = |n: &str| schema.get_field(n).unwrap();
        let now = chrono::Utc::now().timestamp();
        for (i, (host, url, lang, ft, kind, days)) in PAGES.iter().enumerate() {
            let mut d = TantivyDocument::default();
            d.add_u64(f("id"), i as u64 + 1);
            d.add_text(f("url"), url);
            d.add_text(f("url_words"), url.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect::<String>());
            d.add_text(f("host"), host);
            for s in crate::urlnorm::host_suffixes(host) {
                d.add_text(f("host_suffix"), s);
            }
            d.add_text(f("lang"), lang);
            d.add_text(f("title"), format!("Gatti {i}"));
            d.add_text(f("body"), "gatti e altri animali");
            d.add_f64(f("pagerank"), 1.0);
            d.add_i64(f("date"), now - days * 86_400);
            d.add_i64(f("published"), now - days * 86_400);
            d.add_text(f("filetype"), ft);
            if !kind.is_empty() {
                d.add_text(f("kind"), kind);
            }
            d.add_f64(f("quality"), 1.0);
            w.add_document(d).unwrap();
        }
        w.commit().unwrap();
        (dir.clone(), Engine::open(&dir).unwrap())
    }

    fn hosts(e: &Engine, p: Option<Profile>) -> Vec<String> {
        let profile = p.map(|p| Arc::new(Active::new(Arc::new(p), &crate::config::Config::default()).unwrap()));
        let o = SearchOptions { semantic: false, profile, ..Default::default() };
        e.search("gatti", &o).unwrap().hits.into_iter().map(|h| h.host).collect()
    }

    #[test]
    fn filtri_e_pesi_del_profilo() {
        let (dir, e) = engine("filtri");
        let base = || Profile { key: "x".into(), name: "X".into(), ..Default::default() };
        assert_eq!(hosts(&e, None).len(), 4);
        let only = |p: Profile| {
            let mut h = hosts(&e, Some(p));
            h.sort();
            h
        };
        assert_eq!(only(Profile { sites: vec!["esempio.it".into()], ..base() }), vec!["www.esempio.it"]);
        assert_eq!(only(Profile { exclude_sites: vec!["negozio.it".into(), "esempio.org".into()], ..base() }), vec!["altro.it", "www.esempio.it"]);
        assert_eq!(only(Profile { langs: vec!["en".into()], ..base() }), vec!["docs.esempio.org"]);
        assert_eq!(only(Profile { filetypes: vec!["pdf".into()], ..base() }), vec!["docs.esempio.org"]);
        assert_eq!(only(Profile { kinds: vec!["prodotto".into()], ..base() }), vec!["negozio.it"]);
        assert_eq!(only(Profile { exclude_kinds: vec!["prodotto".into()], ..base() }).len(), 3);
        assert_eq!(only(Profile { max_age_days: 30, ..base() }), vec!["altro.it", "www.esempio.it"]);
        assert_eq!(only(Profile { paths: vec!["/blog/".into(), "/manuale/".into()], ..base() }), vec!["docs.esempio.org", "www.esempio.it"]);
        // Più parole: in sequenza, come una frase.
        assert_eq!(only(Profile { paths: vec!["/news/sport/".into()], ..base() }), vec!["altro.it"]);
        assert!(only(Profile { paths: vec!["/sport/news/".into()], ..base() }).is_empty());
        assert_eq!(only(Profile { exclude_paths: vec!["/shop/".into()], ..base() }).len(), 3);
        // Un peso porta il sito in cima senza togliere gli altri.
        let boosted = hosts(&e, Some(Profile { boosts: vec![SiteBoost { sites: vec!["negozio.it".into()], weight: 9.0 }], ..base() }));
        assert_eq!((boosted.len(), boosted[0].as_str()), (4, "negozio.it"));
        // Le pagine arrivate senza passare dai filtri (come quelle aggiunte dalla
        // ricerca semantica) si tolgono dopo.
        let searcher = e.reader.searcher();
        let mut top = searcher.search(&tantivy::query::AllQuery, &tantivy::collector::TopDocs::with_limit(10).order_by_score()).unwrap();
        assert_eq!(top.len(), 4);
        assert_eq!(e.drop_unmatched(&searcher, &mut top, &Profile { exclude_kinds: vec!["prodotto".into()], ..base() }), 1);
        assert_eq!(top.len(), 3);
        let _ = std::fs::remove_dir_all(dir);
    }
}
