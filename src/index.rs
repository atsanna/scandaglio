//! Costruzione dell'indice: dall'archivio del crawler all'indice tantivy.
//! Calcola il PageRank sul grafo dei link, raccoglie il testo dei link in
//! arrivo, scarta i duplicati e quasi-duplicati.

use crate::text::{self, STEM_LANGS, WORDS};
use crate::urlnorm;
use anyhow::{Context, Result};
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use tantivy::schema::{
    Field, IndexRecordOption, Schema, TextFieldIndexing, TextOptions, FAST, INDEXED, STORED, STRING,
};
use tantivy::{Index, IndexWriter, TantivyDocument};
use tracing::info;
use url::Url;

pub fn schema() -> Schema {
    let mut sb = Schema::builder();
    let words = TextOptions::default().set_indexing_options(
        TextFieldIndexing::default()
            .set_tokenizer(WORDS)
            .set_index_option(IndexRecordOption::WithFreqsAndPositions),
    );
    sb.add_u64_field("id", INDEXED | STORED | FAST);
    sb.add_text_field("url", STORED);
    sb.add_text_field("url_words", words.clone());
    sb.add_text_field("host", STRING | STORED);
    sb.add_text_field("host_suffix", STRING);
    sb.add_text_field("lang", STRING | STORED);
    sb.add_text_field("title", words.clone().set_stored());
    sb.add_text_field("description", words.clone().set_stored());
    sb.add_text_field("headings", words.clone());
    sb.add_text_field("body", words.clone().set_stored());
    sb.add_text_field("anchor", words);
    for (code, _) in STEM_LANGS {
        let name = text::stem_field_name(code);
        let opts = TextOptions::default().set_indexing_options(
            TextFieldIndexing::default()
                .set_tokenizer(&name)
                .set_index_option(IndexRecordOption::WithFreqs),
        );
        sb.add_text_field(&name, opts);
    }
    sb.add_f64_field("pagerank", STORED | FAST);
    sb.add_u64_field("depth", FAST);
    // Data per il filtro temporale: solo pagine che dichiarano quando sono state
    // pubblicate (le altre restano fuori dai filtri per data).
    sb.add_i64_field("date", INDEXED | FAST | STORED);
    // Data di pubblicazione dichiarata dalla pagina (0 = sconosciuta), da mostrare.
    sb.add_i64_field("published", STORED | FAST);
    sb.add_u64_field("lang_code", FAST);
    sb.add_i64_field("fetched", STORED);
    sb.build()
}

struct Doc {
    id: i64,
    url: String,
    host: String,
    title: String,
    description: String,
    headings: String,
    body: String,
    lang: String,
    simhash: u64,
    published: i64,
    /// Quando è stata scaricata: data mostrata nella copia cache.
    fetched_at: i64,
}

/// Testi dei link che non dicono nulla della pagina di destinazione.
const GENERIC_ANCHORS: &[&str] = &[
    "qui", "clicca qui", "here", "click here", "leggi", "leggi tutto", "leggi di più",
    "read more", "more", "continua", "link", "this", "questo", "home", "next", "previous",
    "avanti", "indietro", "»", "«", "...", "…",
];

pub fn pagerank(n: usize, edges: &[(usize, usize)], iterations: usize) -> Vec<f64> {
    if n == 0 {
        return vec![];
    }
    let d = 0.85;
    let mut outdeg = vec![0u32; n];
    for &(s, _) in edges {
        outdeg[s] += 1;
    }
    let mut pr = vec![1.0 / n as f64; n];
    for _ in 0..iterations {
        let mut next = vec![0.0; n];
        let dangling: f64 = (0..n).filter(|&i| outdeg[i] == 0).map(|i| pr[i]).sum();
        for &(s, t) in edges {
            next[t] += pr[s] / outdeg[s] as f64;
        }
        let base = (1.0 - d) / n as f64 + d * dangling / n as f64;
        for v in next.iter_mut() {
            *v = base + d * *v;
        }
        pr = next;
    }
    pr
}

fn path_depth(url: &str) -> u64 {
    Url::parse(url)
        .ok()
        .and_then(|u| u.path_segments().map(|s| s.filter(|x| !x.is_empty()).count() as u64))
        .unwrap_or(0)
}

pub fn build(data: &Path) -> Result<()> {
    let conn = Connection::open(data.join("crawl.db")).context("archivio del crawler non trovato: lancia prima `crawl`")?;

    // 1. Pagine archiviate (una sola per URL finale).
    let mut docs: Vec<Doc> = Vec::new();
    let mut id_to_idx: HashMap<i64, usize> = HashMap::new();
    let mut by_final: HashMap<String, usize> = HashMap::new();
    {
        let mut st = conn.prepare(
            "SELECT url_id, final_url, title, description, headings, body, lang, simhash,
                    published, fetched_at
             FROM pages ORDER BY url_id",
        )?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let id: i64 = r.get(0)?;
            let url: String = r.get(1)?;
            if let Some(&i) = by_final.get(&url) {
                id_to_idx.insert(id, i);
                continue;
            }
            let host = Url::parse(&url).map(|u| urlnorm::host_key(&u)).unwrap_or_default();
            let simhash: i64 = r.get(7)?;
            let i = docs.len();
            by_final.insert(url.clone(), i);
            id_to_idx.insert(id, i);
            docs.push(Doc {
                id,
                url,
                host,
                title: r.get(2)?,
                description: r.get(3)?,
                headings: r.get(4)?,
                body: r.get(5)?,
                lang: r.get(6)?,
                simhash: simhash as u64,
                published: r.get(8)?,
                fetched_at: r.get(9)?,
            });
        }
    }
    let n = docs.len();
    info!("{n} pagine distinte nell'archivio");
    if n == 0 {
        anyhow::bail!("nessuna pagina da indicizzare");
    }

    // 2. Grafo dei link fra pagine archiviate e testo dei link in arrivo.
    let mut edges: HashSet<(usize, usize)> = HashSet::new();
    let mut anchors: Vec<Vec<(bool, String)>> = vec![Vec::new(); n];
    {
        let mut st = conn.prepare("SELECT src, dst, anchor FROM links")?;
        let mut rows = st.query([])?;
        while let Some(r) = rows.next()? {
            let (src, dst): (i64, i64) = (r.get(0)?, r.get(1)?);
            let (Some(&s), Some(&t)) = (id_to_idx.get(&src), id_to_idx.get(&dst)) else { continue };
            if s == t {
                continue;
            }
            edges.insert((s, t));
            let anchor: String = r.get(2)?;
            let a = anchor.trim();
            if !a.is_empty() && !GENERIC_ANCHORS.contains(&a.to_lowercase().as_str()) {
                let external = docs[s].host != docs[t].host;
                anchors[t].push((external, a.to_string()));
            }
        }
    }
    let edges: Vec<(usize, usize)> = edges.into_iter().collect();
    info!("{} link fra pagine archiviate", edges.len());
    let pr = pagerank(n, &edges, 40);

    // 3. Quasi-duplicati: simhash a 4 bande da 16 bit, distanza di Hamming ≤ 3.
    //    Fra due copie resta quella con PageRank più alto.
    let mut dup = vec![false; n];
    let mut buckets: HashMap<(u8, u16), Vec<usize>> = HashMap::new();
    for (i, d) in docs.iter().enumerate() {
        if d.body.len() < 300 {
            continue;
        }
        for b in 0..4u8 {
            buckets.entry((b, (d.simhash >> (b * 16)) as u16)).or_default().push(i);
        }
    }
    for group in buckets.values() {
        if group.len() < 2 {
            continue;
        }
        let group = &group[..group.len().min(300)];
        for (k, &a) in group.iter().enumerate() {
            for &b in &group[k + 1..] {
                if dup[a] || dup[b] {
                    continue;
                }
                if (docs[a].simhash ^ docs[b].simhash).count_ones() <= 3 {
                    let loser = if pr[a] >= pr[b] { b } else { a };
                    dup[loser] = true;
                }
            }
        }
    }
    let dups = dup.iter().filter(|x| **x).count();
    info!("{dups} quasi-duplicati scartati");

    // 4. Indice.
    let dir_new = data.join("index.new");
    let dir = data.join("index");
    let dir_old = data.join("index.old");
    if dir_new.exists() {
        std::fs::remove_dir_all(&dir_new)?;
    }
    std::fs::create_dir_all(&dir_new)?;
    let schema = schema();
    let index = Index::create_in_dir(&dir_new, schema.clone())?;
    text::register_tokenizers(&index);
    let f = |name: &str| -> Field { schema.get_field(name).unwrap() };
    let (f_id, f_url, f_url_words, f_host, f_suffix, f_lang) =
        (f("id"), f("url"), f("url_words"), f("host"), f("host_suffix"), f("lang"));
    let (f_title, f_desc, f_head, f_body, f_anchor) =
        (f("title"), f("description"), f("headings"), f("body"), f("anchor"));
    let (f_pr, f_depth) = (f("pagerank"), f("depth"));
    let (f_date, f_published, f_lang_code) = (f("date"), f("published"), f("lang_code"));
    let f_fetched = f("fetched");
    let stem_fields: HashMap<&str, Field> =
        STEM_LANGS.iter().map(|(c, _)| (*c, f(&text::stem_field_name(c)))).collect();

    let mut w: IndexWriter = index.writer(300_000_000)?;
    let mut langs: HashMap<String, usize> = HashMap::new();
    for (i, d) in docs.iter().enumerate() {
        if dup[i] {
            continue;
        }
        let mut doc = TantivyDocument::default();
        doc.add_u64(f_id, d.id as u64);
        doc.add_text(f_url, &d.url);
        let url_words: String =
            d.url.chars().map(|c| if c.is_alphanumeric() { c } else { ' ' }).collect();
        doc.add_text(f_url_words, url_words);
        doc.add_text(f_host, &d.host);
        let host_only = d.host.split(':').next().unwrap_or("");
        for s in urlnorm::host_suffixes(host_only) {
            doc.add_text(f_suffix, s);
        }
        doc.add_text(f_lang, &d.lang);
        doc.add_text(f_title, &d.title);
        doc.add_text(f_desc, &d.description);
        doc.add_text(f_head, &d.headings);
        doc.add_text(f_body, &d.body);

        // Testo dei link in arrivo: prima quelli da altri siti, senza ripetizioni.
        let mut a = std::mem::take(&mut anchors[i]);
        a.sort_by_key(|(external, _)| !*external);
        let mut seen = HashSet::new();
        let mut anchor_text = String::new();
        for (_, t) in a {
            if anchor_text.len() > 3000 {
                break;
            }
            if seen.insert(t.to_lowercase()) {
                anchor_text.push_str(&t);
                anchor_text.push_str(" | ");
            }
        }
        doc.add_text(f_anchor, anchor_text);

        if let Some(&sf) = stem_fields.get(d.lang.as_str()) {
            doc.add_text(sf, format!("{}\n{}\n{}", d.title, d.headings, d.body));
        }
        doc.add_f64(f_pr, pr[i] * n as f64);
        doc.add_u64(f_depth, path_depth(&d.url));
        if d.published > 0 {
            doc.add_i64(f_date, d.published);
        }
        doc.add_i64(f_published, d.published);
        doc.add_u64(f_lang_code, text::lang_code(&d.lang));
        doc.add_i64(f_fetched, d.fetched_at);
        w.add_document(doc)?;
        *langs.entry(if d.lang.is_empty() { "?".into() } else { d.lang.clone() }).or_default() += 1;
    }
    w.commit()?;
    w.wait_merging_threads()?;

    if dir_old.exists() {
        std::fs::remove_dir_all(&dir_old)?;
    }
    if dir.exists() {
        std::fs::rename(&dir, &dir_old)?;
    }
    std::fs::rename(&dir_new, &dir)?;
    if dir_old.exists() {
        std::fs::remove_dir_all(&dir_old)?;
    }

    let mut langs: Vec<_> = langs.into_iter().collect();
    langs.sort_by(|a, b| b.1.cmp(&a.1));
    let top: Vec<String> = langs.iter().take(12).map(|(l, c)| format!("{l} {c}")).collect();
    info!("indice pronto: {} documenti · lingue: {}", n - dups, top.join(", "));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pagerank_stella() {
        // Tre pagine puntano alla 0: la 0 deve avere il PageRank più alto.
        let pr = pagerank(4, &[(1, 0), (2, 0), (3, 0), (0, 1)], 50);
        assert!(pr[0] > pr[1] && pr[1] > pr[2]);
        assert!((pr.iter().sum::<f64>() - 1.0).abs() < 1e-6);
    }
}
