// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! RSS and Atom feeds: during refresh their entries are read, to find new
//! pages right away on the sites that publish them; on the first visit to a
//! suggested site its feeds are looked up (crawl.suggested_feeds).

use super::fetch::read_capped;
use crate::urlnorm;
use anyhow::Result;
use futures::stream::{self, StreamExt};
use rusqlite::{params, Connection};
use std::time::Duration;
use texting_robots::Robot;
use url::Url;

/// The least recently read feeds.
pub(crate) fn load(conn: &Connection, limit: usize) -> Result<Vec<String>> {
    let mut st = conn.prepare("SELECT url FROM feeds ORDER BY checked LIMIT ?1")?;
    let rows = st.query_map(params![limit as i64], |r| r.get(0))?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Text of a tag inside an entry, without CDATA.
fn tag<'a>(block: &'a str, name: &str) -> Option<&'a str> {
    let open = format!("<{name}>");
    let i = block.find(&open)? + open.len();
    let j = block[i..].find(&format!("</{name}>"))?;
    Some(block[i..i + j].trim().trim_start_matches("<![CDATA[").trim_end_matches("]]>").trim())
}

/// Date of an entry: <pubDate> (RSS, RFC 2822), <published>/<updated> (Atom) or <dc:date>.
fn item_date(block: &str) -> Option<i64> {
    ["pubDate", "published", "updated", "dc:date"].iter().filter_map(|t| tag(block, t)).find_map(|s| {
        chrono::DateTime::parse_from_rfc2822(s).map(|d| d.timestamp()).ok().or_else(|| super::recent::lastmod(s))
    })
}

/// Entries of a feed, at most `max`: address (<link>…</link> in RSS,
/// <link href="…"> in Atom) and date if any.
pub fn items(xml: &str, base: &Url, max: usize) -> Vec<(Url, Option<i64>)> {
    let mut out: Vec<(Url, Option<i64>)> = Vec::new();
    for part in xml.split("<item").skip(1).chain(xml.split("<entry").skip(1)) {
        if out.len() >= max {
            break;
        }
        let link = if let Some(i) = part.find("<link>") {
            part[i + 6..].split("</link>").next().map(|s| s.trim().trim_start_matches("<![CDATA[").trim_end_matches("]]>").to_string())
        } else if let Some(i) = part.find("<link") {
            let tag = &part[i..part[i..].find('>').map_or(part.len(), |j| i + j)];
            tag.split("href=").nth(1).map(|s| s.trim_start_matches(['"', '\'']).split(['"', '\'']).next().unwrap_or("").to_string())
        } else {
            None
        };
        if let Some(u) = link.and_then(|l| urlnorm::normalize(base, &l.replace("&amp;", "&"))) {
            if !out.iter().any(|(x, _)| x == &u) {
                out.push((u, item_date(part)));
            }
        }
    }
    out
}

/// Fetches a text (feed or page) up to `cap` bytes: final address and text.
async fn get_text(client: &reqwest::Client, url: Url, cap: usize) -> Option<(Url, String)> {
    let resp = client.get(url).timeout(Duration::from_secs(20)).send().await.ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let final_url = resp.url().clone();
    let ctype = resp.headers().get(reqwest::header::CONTENT_TYPE).and_then(|v| v.to_str().ok()).unwrap_or("").to_ascii_lowercase();
    let bytes = read_capped(resp, cap).await.ok()?;
    Some((final_url, crate::parse::decode(&bytes, &ctype)))
}

/// Reads the feeds (at most 8 at a time) and returns, for each, the entries found.
pub(crate) async fn read_all(client: &reqwest::Client, feeds: Vec<String>) -> Vec<(String, Vec<(Url, Option<i64>)>)> {
    let max = crate::config::current().crawl.feed_max_items;
    stream::iter(feeds)
        .map(|f| async move {
            let items = async {
                let base = Url::parse(&f).ok()?;
                let (url, xml) = get_text(client, base, 4 * 1024 * 1024).await?;
                Some(items(&xml, &url, max))
            }
            .await
            .unwrap_or_default();
            (f, items)
        })
        .buffer_unordered(8)
        .collect()
        .await
}

/// Feeds to try for a site: those declared in the home page, on the same site;
/// if there are none, the paths in crawl.feed_paths.
pub(crate) fn candidates(declared: Vec<Url>, home: &Url, host: &str, paths: &[String]) -> Vec<Url> {
    let mut own: Vec<Url> = declared.into_iter().filter(|u| urlnorm::host_key(u) == host).collect();
    own.dedup();
    if !own.is_empty() {
        return own;
    }
    paths.iter().filter_map(|p| home.join(p.trim()).ok()).filter(|u| urlnorm::host_key(u) == host).collect()
}

/// Looks up the feeds of a suggested site and reads their entries, one request
/// at a time with the site's pause and only where robots.txt allows it. Returns
/// the feeds with at least one entry on the same site, newest entries first.
pub(crate) async fn discover(client: &reqwest::Client, robot: Option<&Robot>, origin: &str, host: &str, pause: Duration) -> Vec<(Url, Vec<(Url, Option<i64>)>)> {
    let cfg = crate::config::current();
    let c = &cfg.crawl;
    let pause = robot.and_then(|r| r.delay).map_or(pause, |d| pause.max(Duration::from_secs_f32(d.clamp(0.0, c.max_crawl_delay_secs as f32))));
    let allowed = |u: &Url| robot.is_none_or(|r| r.allowed(u.as_str()));
    let Ok(home) = Url::parse(&format!("{origin}/")) else { return vec![] };
    let mut declared = Vec::new();
    if allowed(&home) {
        tokio::time::sleep(pause).await;
        if let Some((url, html)) = get_text(client, home.clone(), c.max_page_kb * 1024).await {
            declared = crate::parse::feed_links(&html, &url);
        }
    }
    let list = candidates(declared, &home, host, &c.feed_paths);
    let mut out: Vec<(Url, Vec<(Url, Option<i64>)>)> = Vec::new();
    for feed in list.into_iter().filter(|u| allowed(u)) {
        if out.len() >= c.feed_max_per_site {
            break;
        }
        tokio::time::sleep(pause).await;
        let Some((url, xml)) = get_text(client, feed, 4 * 1024 * 1024).await else { continue };
        // Two paths leading to the same feed (for example /feed and /feed/).
        if urlnorm::host_key(&url) != host || out.iter().any(|(f, _)| f == &url) {
            continue;
        }
        let mut found: Vec<(Url, Option<i64>)> = items(&xml, &url, c.feed_max_items).into_iter().filter(|(u, _)| urlnorm::host_key(u) == host).collect();
        if found.is_empty() {
            continue;
        }
        found.sort_by_key(|(_, d)| std::cmp::Reverse(d.unwrap_or(i64::MIN)));
        out.push((url, found));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rss_and_atom() {
        let base = Url::parse("https://a.it/feed").unwrap();
        let rss = "<rss><channel><pubDate>Mon, 01 Jan 2024 00:00:00 +0000</pubDate><item><title>x</title><link>https://a.it/n1</link>\
            <pubDate>Tue, 01 Dec 2026 08:00:00 +0100</pubDate></item><item><link><![CDATA[/n2]]></link></item></channel></rss>";
        let got = items(rss, &base, 30);
        assert_eq!(got.iter().map(|(u, _)| u.as_str()).collect::<Vec<_>>(), vec!["https://a.it/n1", "https://a.it/n2"]);
        assert_eq!(got[0].1, Some(1_796_108_400));
        assert_eq!(got[1].1, None, "the channel date does not apply to the entries");
        let atom = r#"<feed><updated>2020-01-01T00:00:00Z</updated><entry><link rel="alternate" href="https://a.it/e1"/><updated>2026-12-01T07:00:00Z</updated></entry></feed>"#;
        assert_eq!(items(atom, &base, 30), vec![(Url::parse("https://a.it/e1").unwrap(), Some(1_796_108_400))]);
        assert_eq!(items(rss, &base, 1).len(), 1, "at most max entries");
    }

    #[test]
    fn declared_feeds_or_known_paths() {
        let home = Url::parse("https://www.a.it/").unwrap();
        let html = r#"<html><head><link rel="alternate" type="application/rss+xml" href="/feed/">
            <link rel="alternate" type="application/atom+xml" href="https://feeds.altro.com/a">
            <link rel="alternate" hreflang="en" href="/en/"></head><body></body></html>"#;
        let declared = crate::parse::feed_links(html, &home);
        assert_eq!(declared.len(), 2, "only RSS and Atom, not the translations");
        let paths = vec!["/feed".to_string(), "/rss.xml".to_string()];
        let list = candidates(declared, &home, "www.a.it", &paths);
        assert_eq!(list.iter().map(|u| u.as_str()).collect::<Vec<_>>(), vec!["https://www.a.it/feed/"], "a feed of another site is skipped");
        // No declared feed: the known paths are tried.
        let list = candidates(vec![], &home, "www.a.it", &paths);
        assert_eq!(list.iter().map(|u| u.as_str()).collect::<Vec<_>>(), vec!["https://www.a.it/feed", "https://www.a.it/rss.xml"]);
    }
}
