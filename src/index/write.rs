// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Scrittura dei documenti nell'indice tantivy.

use super::docs::{path_depth, Doc};
use super::graph::anchor_text;
use crate::text::{self, STEM_LANGS};
use crate::urlnorm;
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use tantivy::schema::{Field, Schema};
use tantivy::{IndexWriter, TantivyDocument};

/// Campi dell'indice, risolti una volta sola.
struct Fields {
    id: Field,
    url: Field,
    url_words: Field,
    host: Field,
    suffix: Field,
    lang: Field,
    title: Field,
    desc: Field,
    head: Field,
    body: Field,
    anchor: Field,
    pagerank: Field,
    depth: Field,
    date: Field,
    published: Field,
    lang_code: Field,
    fetched: Field,
    rich: Field,
    kind: Field,
    og_image: Field,
    images: Field,
    img_alt: Field,
    filetype: Field,
    adult: Field,
    quality: Field,
    /// Assente negli indici costruiti prima del conteggio dei tracker (index --nuove su un indice vecchio).
    trackers: Option<Field>,
    stems: HashMap<&'static str, Field>,
}

impl Fields {
    fn new(schema: &Schema) -> Self {
        let f = |name: &str| -> Field { schema.get_field(name).unwrap() };
        Fields {
            id: f("id"),
            url: f("url"),
            url_words: f("url_words"),
            host: f("host"),
            suffix: f("host_suffix"),
            lang: f("lang"),
            title: f("title"),
            desc: f("description"),
            head: f("headings"),
            body: f("body"),
            anchor: f("anchor"),
            pagerank: f("pagerank"),
            depth: f("depth"),
            date: f("date"),
            published: f("published"),
            lang_code: f("lang_code"),
            fetched: f("fetched"),
            rich: f("rich"),
            kind: f("kind"),
            og_image: f("og_image"),
            images: f("images"),
            img_alt: f("img_alt"),
            filetype: f("filetype"),
            adult: f("adult"),
            quality: f("quality"),
            trackers: schema.get_field("trackers").ok(),
            stems: STEM_LANGS.iter().map(|(c, _)| (*c, f(&text::stem_field_name(c)))).collect(),
        }
    }
}

/// Dati calcolati a parte per ogni pagina.
pub(crate) struct Extras {
    /// id dell'archivio → (link in uscita, caratteri del loro testo).
    pub links: HashMap<i64, (u32, u64)>,
    /// Siti per adulti secondo la lista SafeSearch.
    pub adult: HashSet<String>,
}

/// "…/guida.pdf" → "pdf"; le pagine web sono "html".
fn filetype(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url).to_ascii_lowercase();
    let ext = path.rsplit('/').next().and_then(|last| last.rsplit_once('.')).map(|(_, e)| e.to_string());
    match ext.as_deref() {
        Some(e @ ("pdf" | "doc" | "docx" | "odt" | "txt" | "rtf" | "xls" | "xlsx" | "ppt" | "pptx")) => e.to_string(),
        _ => "html".into(),
    }
}

/// Scrive le pagine nell'indice, una alla volta.
pub(crate) struct DocWriter {
    f: Fields,
}

impl DocWriter {
    pub(crate) fn new(schema: &Schema) -> Self {
        DocWriter { f: Fields::new(schema) }
    }

    /// `pagerank` già scalato (1 = media); `anchors`: testi dei link in arrivo.
    pub(crate) fn write(&self, w: &IndexWriter, d: &Doc, anchors: Vec<(bool, String)>, pagerank: f64, extras: &Extras) -> Result<()> {
        let f = &self.f;
        let mut doc = TantivyDocument::default();
        doc.add_u64(f.id, d.id as u64);
        doc.add_text(f.url, &d.url);
        let url_words: String = d.url.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
        doc.add_text(f.url_words, url_words);
        doc.add_text(f.host, &d.host);
        for s in urlnorm::host_suffixes(d.host.split(':').next().unwrap_or("")) {
            doc.add_text(f.suffix, s);
        }
        doc.add_text(f.lang, &d.lang);
        doc.add_text(f.title, &d.title);
        doc.add_text(f.desc, &d.description);
        doc.add_text(f.head, &d.headings);
        doc.add_text(f.body, &d.body);
        doc.add_text(f.anchor, anchor_text(anchors));
        if let Some(&sf) = f.stems.get(d.lang.as_str()) {
            doc.add_text(sf, format!("{}\n{}\n{}", d.title, d.headings, d.body));
        }
        doc.add_f64(f.pagerank, pagerank);
        doc.add_u64(f.depth, path_depth(&d.url));
        if d.published > 0 {
            doc.add_i64(f.date, d.published);
        }
        doc.add_i64(f.published, d.published);
        doc.add_u64(f.lang_code, text::lang_code(&d.lang));
        doc.add_i64(f.fetched, d.fetched_at);
        doc.add_text(f.rich, &d.rich);
        if let Ok(r) = serde_json::from_str::<crate::parse::Rich>(&d.rich) {
            if let Some(k) = r.kind {
                doc.add_text(f.kind, k.to_lowercase());
            }
        }
        // Le pagine dei pacchetti offline (Kiwix), per la modalità offline.
        if d.offline {
            doc.add_text(f.kind, crate::search::OFFLINE_KIND);
        }
        doc.add_text(f.filetype, if d.filetype.is_empty() || d.filetype == "html" { filetype(&d.url) } else { d.filetype.clone() });
        doc.add_u64(f.adult, extras.adult.contains(&d.host) as u64);
        doc.add_f64(f.quality, super::quality::quality(d, extras.links.get(&d.id)));
        if let Some(t) = f.trackers {
            doc.add_i64(t, d.trackers);
        }
        doc.add_text(f.og_image, &d.og_image);
        if !d.images.is_empty() {
            doc.add_text(f.images, &d.images);
            let alts: Vec<crate::parse::Image> = serde_json::from_str(&d.images).unwrap_or_default();
            doc.add_text(f.img_alt, alts.iter().map(|i| i.alt.as_str()).collect::<Vec<_>>().join("\n"));
        }
        w.add_document(doc)?;
        Ok(())
    }
}
