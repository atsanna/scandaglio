//! Feed RSS e Atom: durante l'aggiornamento se ne leggono le voci, per
//! trovare subito le pagine nuove dei siti che li pubblicano.

use super::fetch::read_capped;
use crate::urlnorm;
use anyhow::Result;
use futures::stream::{self, StreamExt};
use rusqlite::{params, Connection};
use std::time::Duration;
use url::Url;

/// I feed letti meno di recente.
pub(crate) fn load(conn: &Connection, limit: usize) -> Result<Vec<String>> {
    let mut st = conn.prepare("SELECT url FROM feeds ORDER BY checked LIMIT ?1")?;
    let rows = st.query_map(params![limit as i64], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Indirizzi delle voci: <link>…</link> (RSS) e <link href="…"> (Atom).
pub fn item_links(xml: &str, base: &Url) -> Vec<Url> {
    let mut out = Vec::new();
    for part in xml.split("<item").skip(1).chain(xml.split("<entry").skip(1)) {
        let link = if let Some(i) = part.find("<link>") {
            part[i + 6..].split("</link>").next().map(|s| s.trim().trim_start_matches("<![CDATA[").trim_end_matches("]]>").to_string())
        } else if let Some(i) = part.find("<link") {
            let tag = &part[i..part[i..].find('>').map_or(part.len(), |j| i + j)];
            tag.split("href=").nth(1).map(|s| s.trim_start_matches(['"', '\'']).split(['"', '\'']).next().unwrap_or("").to_string())
        } else {
            None
        };
        if let Some(u) = link.and_then(|l| urlnorm::normalize(base, &l.replace("&amp;", "&"))) {
            if !out.contains(&u) {
                out.push(u);
            }
        }
        if out.len() >= 30 {
            break;
        }
    }
    out
}

/// Legge i feed (al più 8 alla volta) e restituisce, per ciascuno, le voci trovate.
pub(crate) async fn read_all(client: &reqwest::Client, feeds: Vec<String>) -> Vec<(String, Vec<Url>)> {
    stream::iter(feeds)
        .map(|f| async move {
            let items = async {
                let base = Url::parse(&f).ok()?;
                let resp = client.get(base.clone()).timeout(Duration::from_secs(20)).send().await.ok()?;
                if !resp.status().is_success() {
                    return None;
                }
                let bytes = read_capped(resp, 4 * 1024 * 1024).await.ok()?;
                Some(item_links(&String::from_utf8_lossy(&bytes), &base))
            }
            .await
            .unwrap_or_default();
            (f, items)
        })
        .buffer_unordered(8)
        .collect()
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rss_e_atom() {
        let base = Url::parse("https://a.it/feed").unwrap();
        let rss = "<rss><channel><item><title>x</title><link>https://a.it/n1</link></item><item><link><![CDATA[/n2]]></link></item></channel></rss>";
        assert_eq!(item_links(rss, &base).iter().map(|u| u.as_str()).collect::<Vec<_>>(), vec!["https://a.it/n1", "https://a.it/n2"]);
        let atom = r#"<feed><entry><link rel="alternate" href="https://a.it/e1"/></entry></feed>"#;
        assert_eq!(item_links(atom, &base)[0].as_str(), "https://a.it/e1");
    }
}
