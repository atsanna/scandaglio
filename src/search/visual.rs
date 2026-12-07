// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Immagini cercate per contenuto nella scheda Immagini ([images]): la ricerca
//! diventa un vettore con la parte testuale del modello, si cercano le immagini
//! con il vettore più vicino (confronto con tutte, in parallelo), si tengono
//! quelle delle pagine che passano gli stessi filtri della ricerca (SafeSearch,
//! lingua, sito, date, profilo, siti esclusi) e si fondono per posizione con le
//! immagini trovate per testo.

use super::images::{dedup_key, ImageHit};
use super::query::ParsedQuery;
use super::{Engine, SearchOptions};
use crate::vision::model::TextEncoder;
use crate::vision::store::{url_hash, Store, KEY_OG};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tantivy::collector::DocSetCollector;
use tantivy::query::{BooleanQuery, Occur, Query, TermSetQuery};
use tantivy::schema::Value;
use tantivy::{Searcher, TantivyDocument, Term};

/// Vettore della ricerca in arrivo da un altro thread (e coseno minimo).
pub(crate) type Pending<'a> = Box<dyn FnOnce() -> Option<(Arc<Vec<f32>>, f32)> + 'a>;

/// Ricerche tenute con il loro vettore (le stesse ricerche tornano spesso, per esempio cambiando pagina).
const CACHE: usize = 512;

pub struct Visual {
    store: Store,
    data: PathBuf,
    model: String,
    cache: Mutex<HashMap<String, Arc<Vec<f32>>>>,
}

/// La parte testuale del modello si carica una volta sola per processo (per modello),
/// anche quando i vettori delle immagini si ricaricano.
static TEXT: Mutex<Option<(String, Option<Arc<TextEncoder>>)>> = Mutex::new(None);

impl Visual {
    /// Disponibile se la funzione è accesa e ci sono il modello e i vettori (dello stesso modello).
    pub fn load(data: &Path) -> Option<Self> {
        let cfg = crate::config::current();
        let ic = &cfg.images;
        if !ic.enabled || !crate::vision::model::is_present(data, &ic.model) {
            return None;
        }
        let store = match Store::load(data) {
            Ok(Some(s)) => s,
            Ok(None) => return None,
            Err(e) => {
                tracing::warn!("vettori delle immagini non letti: {e:#}");
                return None;
            }
        };
        if store.model != ic.model {
            tracing::warn!("vettori delle immagini calcolati con {} invece di {}: lancia scandaglio immagini", store.model, ic.model);
            return None;
        }
        if store.is_empty() {
            return None;
        }
        Some(Visual { store, data: data.to_path_buf(), model: ic.model.clone(), cache: Mutex::new(HashMap::new()) })
    }

    fn encoder(&self) -> Option<Arc<TextEncoder>> {
        let mut g = TEXT.lock().unwrap_or_else(|e| e.into_inner());
        if g.as_ref().is_none_or(|(m, _)| *m != self.model) {
            let e = TextEncoder::load(&self.data, &self.model).map_err(|e| tracing::warn!("modello delle immagini: {e:#}")).ok().map(Arc::new);
            *g = Some((self.model.clone(), e));
        }
        g.as_ref().and_then(|(_, e)| e.clone())
    }

    /// Vettore della ricerca e coseno minimo (da images.min_logit).
    fn query(&self, text: &str) -> Option<(Arc<Vec<f32>>, f32)> {
        let enc = self.encoder()?;
        let min = enc.cosine_for_logit(crate::config::current().images.min_logit);
        let key = text.trim().to_lowercase();
        if let Some(v) = self.cache.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return Some((v.clone(), min));
        }
        let v = Arc::new(enc.embed_query(&key).map_err(|e| tracing::warn!("vettore della ricerca per le immagini: {e:#}")).ok()?);
        let mut c = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if c.len() >= CACHE {
            c.clear();
        }
        c.insert(key, v.clone());
        Some((v, min))
    }

    /// Carica il modello in anticipo, così la prima ricerca non lo aspetta.
    pub fn warm_up(&self) {
        let _ = self.query("avvio");
    }
}

impl Engine {
    pub fn set_visual(&mut self, v: Option<Visual>) {
        self.visual = v;
    }

    /// La ricerca per contenuto serve a questa ricerca? (scheda Immagini, accesa, con i vettori).
    pub(crate) fn visual_wanted(&self, o: &SearchOptions) -> bool {
        let cfg = crate::config::current();
        o.vertical == super::Vertical::Images && !o.verbatim && cfg.images.enabled && cfg.images.weight > 0.0 && self.visual.is_some()
    }

    /// Vettore di una ricerca per le immagini e coseno minimo.
    pub(crate) fn visual_query(&self, text: &str) -> Option<(Arc<Vec<f32>>, f32)> {
        self.visual.as_ref()?.query(text)
    }

    /// Le immagini trovate per contenuto, già filtrate, fuse con quelle per testo.
    pub(crate) fn visual_images(&self, searcher: &Searcher, pq: &ParsedQuery, o: &SearchOptions, text_hits: Vec<ImageHit>, q: Option<(Arc<Vec<f32>>, f32)>) -> Vec<ImageHit> {
        let cfg = crate::config::current();
        let ic = &cfg.images;
        let (Some(vis), Some((qv, min))) = (self.visual.as_ref(), q) else { return text_hits };
        let found = vis.store.nearest(&qv, ic.candidates, min);
        if found.is_empty() {
            return text_hits;
        }
        // Pagine che passano i filtri, fra quelle che contengono le immagini trovate (tre per immagine al massimo).
        let mut ids: Vec<u64> = found.iter().flat_map(|(_, h)| vis.store.refs_of(*h).iter().take(3).map(|r| r.doc)).collect();
        ids.sort_unstable();
        ids.dedup();
        let docs = self.allowed_docs(searcher, pq, o, &ids);
        let max = cfg.search.max_images;
        let mut visual: Vec<ImageHit> = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for (_, h) in &found {
            for r in vis.store.refs_of(*h).iter().take(3) {
                let Some(d) = docs.get(&r.doc) else { continue };
                let Some((k, url, alt)) = self.locate(d, *h, r.key) else { continue };
                let key = dedup_key(&url);
                if seen.insert(key.clone()) {
                    let get = |f| d.get_first(f).and_then(|v| v.as_str()).unwrap_or("").to_string();
                    visual.push(ImageHit { doc: r.doc, k, alt, page_url: get(self.f.url), page_title: get(self.f.title), host: get(self.f.host), key });
                }
                break;
            }
            if visual.len() >= max {
                break;
            }
        }
        fuse_hits(text_hits, visual, ic.weight, cfg.semantic.fusion_k, max)
    }

    /// I documenti fra `ids` che passano i filtri della ricerca, per id.
    fn allowed_docs(&self, searcher: &Searcher, pq: &ParsedQuery, o: &SearchOptions, ids: &[u64]) -> HashMap<u64, TantivyDocument> {
        let (mut clauses, _) = self.filter_clauses(pq, o);
        let terms: Vec<Term> = ids.iter().map(|id| Term::from_field_u64(self.f.id, *id)).collect();
        clauses.push((Occur::Must, Box::new(TermSetQuery::new(terms)) as Box<dyn Query>));
        let Ok(addrs) = searcher.search(&BooleanQuery::new(clauses), &DocSetCollector) else { return HashMap::new() };
        addrs
            .into_iter()
            .filter_map(|a| searcher.doc::<TantivyDocument>(a).ok())
            .filter_map(|d| Some((d.get_first(self.f.id)?.as_u64()?, d)))
            .collect()
    }

    /// Posizione attuale dell'immagine `hash` nella pagina: quella salvata se è
    /// ancora lei, altrimenti la si cerca (la pagina può essere cambiata dopo il
    /// calcolo dei vettori). Restituisce chiave per la miniatura, indirizzo e testo alternativo.
    fn locate(&self, d: &TantivyDocument, hash: u64, key: u16) -> Option<(String, String, String)> {
        let og = || d.get_first(self.f.og_image).and_then(|v| v.as_str()).filter(|u| url_hash(u) == hash).map(|u| ("og".to_string(), u.to_string(), String::new()));
        let images = self.images_of(d);
        let at = |n: usize| images.get(n).filter(|i| url_hash(&i.url) == hash).map(|i| (n.to_string(), i.url.clone(), i.alt.clone()));
        if key == KEY_OG {
            return og().or_else(|| (0..images.len().min(100)).find_map(at));
        }
        at(key as usize).or_else(|| (0..images.len().min(100)).find_map(at)).or_else(og)
    }
}

/// Fusione per posizione delle immagini trovate per testo e per contenuto (peso `weight`).
fn fuse_hits(text: Vec<ImageHit>, visual: Vec<ImageHit>, weight: f32, k: f32, max: usize) -> Vec<ImageHit> {
    let tk: Vec<String> = text.iter().map(|h| h.key.clone()).collect();
    let vk: Vec<String> = visual.iter().map(|h| h.key.clone()).collect();
    let order = crate::vision::fuse(&[(&tk[..], 1.0), (&vk[..], weight)], k);
    let mut by_key: HashMap<String, ImageHit> = HashMap::with_capacity(text.len() + visual.len());
    // A parità di immagine resta quella trovata per testo (ha la didascalia pertinente).
    for h in visual.into_iter().chain(text) {
        by_key.insert(h.key.clone(), h);
    }
    order.into_iter().filter_map(|k| by_key.remove(&k)).take(max).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hit(key: &str, alt: &str) -> ImageHit {
        ImageHit { doc: 1, k: "0".into(), alt: alt.into(), page_url: String::new(), page_title: String::new(), host: String::new(), key: key.into() }
    }

    #[test]
    fn fusione_delle_immagini() {
        let text = vec![hit("a", "testo"), hit("b", "")];
        let visual = vec![hit("c", ""), hit("a", "contenuto")];
        let out = fuse_hits(text, visual, 1.0, 60.0, 10);
        assert_eq!(out.iter().map(|h| h.key.as_str()).collect::<Vec<_>>(), vec!["a", "c", "b"]);
        // La stessa immagine trovata in tutti e due i modi tiene la didascalia della ricerca per testo.
        assert_eq!(out[0].alt, "testo");
        let out = fuse_hits(vec![hit("a", "")], vec![hit("c", ""), hit("d", "")], 1.0, 60.0, 2);
        assert_eq!(out.len(), 2);
    }
}
