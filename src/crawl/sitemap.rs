//! Sitemap dichiarate nel robots.txt: elenchi di pagine del sito, anche
//! compressi (.gz) o divisi in più file (indice di sitemap).

use super::fetch::read_capped;
use crate::urlnorm;
use std::io::Read;
use std::time::Duration;
use url::Url;

/// Indirizzi letti al massimo dalle sitemap di un sito.

/// Valori dei tag <loc>…</loc>.
pub fn locs(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find("<loc>") {
        rest = &rest[i + 5..];
        let Some(j) = rest.find("</loc>") else { break };
        let v = rest[..j].trim().trim_start_matches("<![CDATA[").trim_end_matches("]]>").trim();
        out.push(v.replace("&amp;", "&"));
        rest = &rest[j + 6..];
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

/// Pagine del sito elencate nelle sitemap (solo dello stesso sito).
pub async fn discover(client: &reqwest::Client, sitemaps: &[String], host: &str, pause: Duration) -> Vec<Url> {
    let cfg = crate::config::current();
    let (max_urls, max_files) = (cfg.crawl.sitemap_max_urls, cfg.crawl.sitemap_max_files);
    let mut queue: Vec<String> = sitemaps.iter().take(max_files).cloned().collect();
    let mut out: Vec<Url> = Vec::new();
    let mut files = 0;
    while let Some(sm) = queue.pop() {
        if files >= max_files || out.len() >= max_urls {
            break;
        }
        files += 1;
        tokio::time::sleep(pause).await;
        let Some(xml) = get_text(client, &sm).await else { continue };
        let found = locs(&xml);
        if xml.contains("<sitemapindex") {
            queue.extend(found.into_iter().take(max_files));
            continue;
        }
        for u in found {
            if let Some(url) = urlnorm::parse_abs(&u).filter(|x| urlnorm::host_key(x) == host) {
                out.push(url);
                if out.len() >= max_urls {
                    break;
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legge_le_loc() {
        let xml = "<urlset><url><loc>https://a.it/x?p=1&amp;q=2</loc></url><url><loc><![CDATA[https://a.it/y]]></loc></url></urlset>";
        assert_eq!(locs(xml), vec!["https://a.it/x?p=1&q=2", "https://a.it/y"]);
    }
}
