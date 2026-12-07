// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Sitemap dichiarate nel robots.txt: elenchi di pagine del sito, anche
//! compressi (.gz) o divisi in più file (indice di sitemap).

use super::fetch::read_capped;
use crate::urlnorm;
use std::io::Read;
use std::time::Duration;
use url::Url;

/// Valori dei tag <loc>…</loc>.
#[cfg(test)]
pub fn locs(xml: &str) -> Vec<String> {
    entries(xml).into_iter().map(|(l, _)| l).collect()
}

/// Valore di un tag dentro un blocco.
fn tag<'a>(block: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let i = block.find(&open)? + open.len();
    let j = block[i..].find(&format!("</{name}>"))?;
    Some(block[i..i + j].trim().trim_start_matches("<![CDATA[").trim_end_matches("]]>").trim())
}

/// Voci di una sitemap o di un indice di sitemap: (indirizzo, lastmod).
pub fn entries(xml: &str) -> Vec<(String, Option<i64>)> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find("<loc>") {
        // Il blocco della voce va fino alla fine di <url> o <sitemap>, o alla <loc> seguente.
        let start = rest[..i].rfind('<').map_or(i, |_| i);
        let after = &rest[start..];
        let end = ["</url>", "</sitemap>"].iter().filter_map(|t| after.find(t)).min().unwrap_or(after.len());
        let block = &after[..end];
        if let Some(loc) = tag(block, "loc") {
            out.push((loc.replace("&amp;", "&"), tag(block, "lastmod").and_then(super::recent::lastmod)));
        }
        rest = &after[end.max(5).min(after.len())..];
    }
    out
}

async fn get_text(client: &reqwest::Client, url: &str) -> Option<String> {
    let resp = client.get(url).timeout(Duration::from_secs(20)).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let bytes = read_capped(resp, 8 * 1024 * 1024).await.ok()?;
    if bytes.starts_with(&[0x1f, 0x8b]) {
        let mut s = String::new();
        flate2::read::GzDecoder::new(&bytes[..]).take(32 * 1024 * 1024).read_to_string(&mut s).ok()?;
        Some(s)
    } else {
        Some(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// Pagine del sito elencate nelle sitemap (solo dello stesso sito), con la loro
/// data (lastmod, altrimenti quella nell'indirizzo) se c'è.
pub async fn discover(client: &reqwest::Client, sitemaps: &[String], host: &str, pause: Duration) -> Vec<(Url, Option<i64>)> {
    let cfg = crate::config::current();
    let (max_urls, max_files) = (cfg.crawl.sitemap_max_urls, cfg.crawl.sitemap_max_files);
    let recent = cfg.crawl.prefer_recent;
    let mut queue: Vec<String> = sitemaps.to_vec();
    let mut found: Vec<(Url, Option<i64>)> = Vec::new();
    let mut files = 0;
    while !queue.is_empty() && files < max_files {
        let sm = queue.remove(0);
        files += 1;
        tokio::time::sleep(pause).await;
        let Some(xml) = get_text(client, &sm).await else { continue };
        let mut items = entries(&xml);
        if xml.contains("<sitemapindex") {
            // Prima le sitemap delle notizie e le più recenti.
            if recent {
                items.sort_by_key(|(l, d)| (!l.contains("news"), std::cmp::Reverse(d.unwrap_or(0))));
            }
            queue.splice(0..0, items.into_iter().map(|(l, _)| l));
            continue;
        }
        for (u, d) in items {
            if let Some(url) = urlnorm::parse_abs(&u).filter(|x| urlnorm::host_key(x) == host) {
                let date = d.or_else(|| super::recent::url_date(&url));
                if !super::recent::too_old(date) {
                    found.push((url, date));
                }
            }
        }
    }
    // Le pagine più recenti per prime (quelle senza data in fondo, nell'ordine della sitemap).
    if recent {
        found.sort_by_key(|(_, d)| std::cmp::Reverse(d.unwrap_or(i64::MIN)));
    }
    found.truncate(max_urls);
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legge_le_loc() {
        let xml = "<urlset><url><loc>https://a.it/x?p=1&amp;q=2</loc></url><url><loc><![CDATA[https://a.it/y]]></loc></url></urlset>";
        assert_eq!(locs(xml), vec!["https://a.it/x?p=1&q=2", "https://a.it/y"]);
        let idx = "<sitemapindex><sitemap><loc>https://a.it/s1.xml</loc><lastmod>2014-07-30</lastmod></sitemap><sitemap><loc>https://a.it/s2.xml</loc><lastmod>2026-12-01T08:00:00+01:00</lastmod></sitemap></sitemapindex>";
        let e = entries(idx);
        assert_eq!(e.len(), 2);
        assert!(e[1].1.unwrap() > e[0].1.unwrap());
    }
}
