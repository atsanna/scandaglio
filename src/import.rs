//! Import da Common Crawl: i file WET contengono il testo già estratto di
//! decine di migliaia di pagine. Si leggono in streaming e le pagine entrano
//! nell'archivio come quelle scaricate dal crawler, nel limite di pagine.

use crate::store::{self, DbMsg, PageRec, ST_STORED};
use crate::text::{iso3_to_2, simhash};
use crate::urlnorm;
use anyhow::{Context, Result};
use flate2::read::MultiGzDecoder;
use std::collections::HashSet;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use tracing::info;

const COLLINFO: &str = "https://index.commoncrawl.org/collinfo.json";
const DATA: &str = "https://data.commoncrawl.org";

/// Una pagina di un file WET.
pub struct WetRecord {
    pub url: String,
    pub lang: String,
    pub text: String,
}

/// Legge i record di tipo "conversion" (testo delle pagine) da un WET.
pub fn read_wet<R: Read>(reader: R, mut each: impl FnMut(WetRecord) -> bool) -> Result<usize> {
    let mut r = BufReader::new(reader);
    let mut n = 0;
    loop {
        let (mut kind, mut url, mut lang, mut len) = (String::new(), String::new(), String::new(), 0usize);
        let mut line = String::new();
        // Intestazioni fino alla riga vuota.
        let mut started = false;
        loop {
            line.clear();
            if r.read_line(&mut line)? == 0 {
                return Ok(n);
            }
            let l = line.trim_end();
            if l.is_empty() {
                if started {
                    break;
                }
                continue;
            }
            started = true;
            if let Some((k, v)) = l.split_once(": ") {
                match k {
                    "WARC-Type" => kind = v.to_string(),
                    "WARC-Target-URI" => url = v.to_string(),
                    "WARC-Identified-Content-Language" => lang = v.split(',').next().unwrap_or("").to_string(),
                    "Content-Length" => len = v.trim().parse().unwrap_or(0),
                    _ => {}
                }
            }
        }
        let mut body = vec![0u8; len];
        r.read_exact(&mut body)?;
        if kind == "conversion" && !url.is_empty() {
            n += 1;
            if !each(WetRecord { url, lang: iso3_to_2(&lang).to_string(), text: String::from_utf8_lossy(&body).into_owned() }) {
                return Ok(n);
            }
        }
    }
}

/// Indirizzo del primo file WET della raccolta più recente.
async fn latest_wet_url(client: &reqwest::Client) -> Result<String> {
    let info: serde_json::Value = client.get(COLLINFO).send().await?.error_for_status()?.json().await?;
    let id = info[0]["id"].as_str().context("elenco delle raccolte vuoto")?.to_string();
    let paths = client.get(format!("{DATA}/crawl-data/{id}/wet.paths.gz")).send().await?.error_for_status()?.bytes().await?;
    let mut text = String::new();
    MultiGzDecoder::new(&paths[..]).read_to_string(&mut text)?;
    let first = text.lines().next().context("nessun file WET nella raccolta")?;
    Ok(format!("{DATA}/{first}"))
}

/// Scarica un file in data/import/ (se non c'è già) e ne restituisce il percorso.
async fn download(data: &Path, url: &str) -> Result<PathBuf> {
    let dir = data.join("import");
    std::fs::create_dir_all(&dir)?;
    let name = url.rsplit('/').next().unwrap_or("commoncrawl.warc.wet.gz");
    let target = dir.join(name);
    if target.is_file() {
        return Ok(target);
    }
    info!("scarico {url}");
    let client = reqwest::Client::builder().user_agent(crate::crawl::USER_AGENT).build()?;
    let mut resp = client.get(url).send().await?.error_for_status()?;
    let tmp = target.with_extension("part");
    let mut out = std::fs::File::create(&tmp)?;
    let mut done = 0u64;
    while let Some(chunk) = resp.chunk().await? {
        std::io::Write::write_all(&mut out, &chunk)?;
        done += chunk.len() as u64;
    }
    std::fs::rename(&tmp, &target)?;
    info!("scaricati {} MB in {}", done / 1_048_576, target.display());
    Ok(target)
}

/// Importa un file WET (percorso locale, indirizzo, o "ultimo") fino a `max_pages` pagine in archivio.
pub async fn run(data: &Path, source: &str, max_pages: usize) -> Result<()> {
    let path = if source == "ultimo" {
        let client = reqwest::Client::builder().user_agent(crate::crawl::USER_AGENT).build()?;
        download(data, &latest_wet_url(&client).await?).await?
    } else if source.starts_with("http://") || source.starts_with("https://") {
        download(data, source).await?
    } else {
        PathBuf::from(source)
    };
    std::fs::create_dir_all(data)?;
    let db_path = data.join("crawl.db");
    let conn = store::open(&db_path)?;
    let (rows, stored) = store::load_state(&conn)?;
    drop(conn);
    let mut seen: HashSet<String> = rows.iter().map(|r| r.url.clone()).collect();
    let mut next_id = rows.iter().map(|r| r.id).max().unwrap_or(0) + 1;
    let (db, writer) = store::spawn_writer(db_path)?;
    let mut added = 0usize;
    let room = max_pages.saturating_sub(stored);
    info!("import da {}: posto per {room} pagine", path.display());
    let file = std::fs::File::open(&path).with_context(|| format!("apertura di {}", path.display()))?;
    let read = read_wet(MultiGzDecoder::new(file), |rec| {
        if added >= room {
            return false;
        }
        let Some(u) = urlnorm::parse_abs(&rec.url) else { return true };
        if rec.text.chars().count() < 200 || !seen.insert(u.as_str().to_string()) {
            return true;
        }
        let title: String = rec.text.lines().next().unwrap_or("").chars().take(200).collect();
        let body: String = rec.text.lines().skip(1).collect::<Vec<_>>().join("\n").chars().take(100_000).collect();
        let id = next_id;
        next_id += 1;
        let _ = db.send(DbMsg::Url { id, url: u.as_str().into(), host: urlnorm::host_key(&u), depth: 0 });
        let page = PageRec {
            final_url: u.as_str().into(),
            title,
            description: body.chars().take(240).collect(),
            headings: String::new(),
            simhash: simhash(&body),
            body,
            lang: rec.lang,
            http_status: 200,
            published: None,
            rich: String::new(),
            images: String::new(),
            og_image: String::new(),
            filetype: "html".into(),
        };
        let _ = db.send(DbMsg::Done { id, status: ST_STORED, page: Some(page), links: vec![] });
        added += 1;
        true
    })?;
    drop(db);
    writer.join().map_err(|_| anyhow::anyhow!("thread di scrittura terminato male"))??;
    info!("import finito: {read} pagine lette, {added} aggiunte all'archivio");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legge_un_wet() {
        let rec = |kind: &str, url: &str, text: &str| {
            format!("WARC/1.0\r\nWARC-Type: {kind}\r\nWARC-Target-URI: {url}\r\nWARC-Identified-Content-Language: ita,eng\r\nContent-Length: {}\r\n\r\n{text}\r\n\r\n", text.len())
        };
        let wet = rec("warcinfo", "", "info") + &rec("conversion", "https://a.it/x", "Titolo\nTesto della pagina");
        let mut got = vec![];
        read_wet(wet.as_bytes(), |r| {
            got.push((r.url, r.lang, r.text));
            true
        })
        .unwrap();
        assert_eq!(got, vec![("https://a.it/x".to_string(), "it".to_string(), "Titolo\nTesto della pagina".to_string())]);
    }
}
