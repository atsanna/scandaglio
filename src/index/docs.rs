//! Pagine dell'archivio da indicizzare, una sola per URL finale.

use crate::urlnorm;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::HashMap;
use url::Url;

pub(crate) struct Doc {
    pub(crate) id: i64,
    pub(crate) url: String,
    pub(crate) host: String,
    pub(crate) title: String,
    pub(crate) description: String,
    pub(crate) headings: String,
    pub(crate) body: String,
    pub(crate) lang: String,
    pub(crate) simhash: u64,
    pub(crate) published: i64,
    /// Quando è stata scaricata: data mostrata nella copia cache.
    pub(crate) fetched_at: i64,
    pub(crate) rich: String,
    pub(crate) images: String,
    pub(crate) og_image: String,
    pub(crate) filetype: String,
}

/// Le pagine e, per ogni id dell'archivio, la posizione della pagina in `docs`
/// (pagine diverse arrivate allo stesso URL finale puntano alla stessa).
pub(crate) fn load_docs(conn: &Connection) -> Result<(Vec<Doc>, HashMap<i64, usize>)> {
    let mut docs: Vec<Doc> = Vec::new();
    let mut id_to_idx: HashMap<i64, usize> = HashMap::new();
    let mut by_final: HashMap<String, usize> = HashMap::new();
    let mut st = conn.prepare(
        "SELECT url_id, final_url, title, description, headings, body, lang, simhash,
                published, fetched_at, rich, images, og_image, filetype, body_z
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
            body: crate::store::unpack(r.get(5)?, r.get(14)?),
            lang: r.get(6)?,
            simhash: simhash as u64,
            published: r.get(8)?,
            fetched_at: r.get(9)?,
            rich: r.get(10)?,
            images: r.get(11)?,
            og_image: r.get(12)?,
            filetype: r.get(13)?,
        });
    }
    Ok((docs, id_to_idx))
}

/// Numero di pezzi del percorso: /a/b/c → 3.
pub(crate) fn path_depth(url: &str) -> u64 {
    Url::parse(url)
        .ok()
        .and_then(|u| u.path_segments().map(|s| s.filter(|x| !x.is_empty()).count() as u64))
        .unwrap_or(0)
}
