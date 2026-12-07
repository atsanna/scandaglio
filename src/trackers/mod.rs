// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Third-party trackers: scripts, pixels, iframes and stylesheets from another
//! site that appear in the EasyPrivacy list (data/liste/tracker.txt, downloaded
//! and reduced by `scandaglio lists`). For each page the crawler counts the
//! distinct tracking sites the page loads something from; search ranks pages
//! that have them slightly lower (search.tracker_weight).

pub(crate) mod easylist;

use crate::urlnorm;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use url::Url;

/// The reduced list, in the data directory.
pub const LIST: &str = "liste/tracker.txt";

/// Unknown count: page imported from Common Crawl (text only), stored
/// before this feature existed, or without a tracker list.
pub const UNKNOWN: i64 = -1;

/// Tracking domains and path rules, ready for matching.
#[derive(Default)]
pub struct List {
    domains: HashSet<String>,
    paths: HashMap<String, Vec<String>>,
    allowed: HashSet<String>,
}

impl List {
    /// From the lines of the reduced list (see easylist::reduce).
    pub fn from_lines<'a>(lines: impl IntoIterator<Item = &'a str>) -> Self {
        let mut l = List::default();
        for line in lines.into_iter().map(str::trim).filter(|x| !x.is_empty() && !x.starts_with('#')) {
            if let Some(d) = line.strip_prefix("@@") {
                l.allowed.insert(d.to_string());
                continue;
            }
            let end = line.find(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))).unwrap_or(line.len());
            let (d, p) = line.split_at(end);
            if p.is_empty() {
                l.domains.insert(d.to_string());
            } else {
                l.paths.entry(d.to_string()).or_default().push(p.to_string());
            }
        }
        l
    }

    /// The list saved in the data directory, if there is one.
    pub fn load(data: &Path) -> Option<Self> {
        let text = std::fs::read_to_string(data.join(LIST)).ok()?;
        let l = List::from_lines(text.lines());
        (!l.is_empty()).then_some(l)
    }

    pub fn is_empty(&self) -> bool {
        self.domains.is_empty() && self.paths.is_empty()
    }

    pub fn len(&self) -> usize {
        self.domains.len() + self.paths.values().map(Vec::len).sum::<usize>()
    }

    /// True if the address belongs to a tracker according to the list.
    pub fn matches(&self, u: &Url) -> bool {
        let Some(host) = u.host_str() else { return false };
        let host = host.to_ascii_lowercase();
        let suffixes = urlnorm::host_suffixes(&host);
        if suffixes.iter().any(|s| self.allowed.contains(s)) {
            return false;
        }
        if suffixes.iter().any(|s| self.domains.contains(s)) {
            return true;
        }
        // The rest of the address after the host name: port, path, query.
        let s = u.as_str();
        let rest = s.find(host.as_str()).map(|i| &s[i + host.len()..]).unwrap_or("");
        suffixes
            .iter()
            .filter_map(|d| self.paths.get(d))
            .flatten()
            .any(|p| easylist::pattern_matches(p, rest))
    }
}

/// Second levels used as public suffixes under country domains
/// (co.uk, com.br, gov.it…): enough to tell sites apart.
const SECOND_LEVEL: &[&str] = &[
    "ac", "co", "com", "edu", "gob", "go", "gov", "gouv", "ltd", "me", "mil", "ne", "net", "nhs", "nic", "nom",
    "or", "org", "plc", "sch", "asso", "info", "biz",
];

/// The site of a host name (registrable domain, approximately):
/// "www.repubblica.it" → "repubblica.it", "news.bbc.co.uk" → "bbc.co.uk".
pub fn site(host: &str) -> String {
    let host = host.split(':').next().unwrap_or(host).trim_end_matches('.').to_ascii_lowercase();
    if host.parse::<std::net::Ipv4Addr>().is_ok() || host.starts_with('[') {
        return host;
    }
    let labels: Vec<&str> = host.split('.').collect();
    let n = labels.len();
    if n <= 2 {
        return host;
    }
    let keep = if labels[n - 1].len() == 2 && SECOND_LEVEL.contains(&labels[n - 2]) { 3 } else { 2 };
    labels[n.saturating_sub(keep)..].join(".")
}

/// Distinct tracking sites among the resources of a page that live on another
/// site, in alphabetical order.
pub fn found(page: &Url, resources: &[Url], list: &List) -> Vec<String> {
    let own = site(page.host_str().unwrap_or(""));
    let mut out: BTreeSet<String> = BTreeSet::new();
    for r in resources {
        let Some(h) = r.host_str() else { continue };
        let s = site(h);
        if s != own && !out.contains(&s) && list.matches(r) {
            out.insert(s);
        }
    }
    out.into_iter().collect()
}

/// Ranking factor for a page with `n` trackers: 1 if it has none or if it is
/// unknown (n < 0), then it decreases slowly with the logarithm: with weight 0.15
/// it is about 0.91 with one tracker, 0.83 with three, 0.74 with ten.
pub fn factor(weight: f32, n: i64) -> f32 {
    if weight <= 0.0 || n <= 0 {
        return 1.0;
    }
    1.0 / (1.0 + weight * (1.0 + n as f32).ln())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list() -> List {
        List::from_lines(["google-analytics.com", "googletagmanager.com", "doubleclick.net", "facebook.com/tr?", "connect.facebook.net^*/fbds.js", "@@ok.doubleclick.net"])
    }

    fn u(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn sites() {
        assert_eq!(site("www.repubblica.it"), "repubblica.it");
        assert_eq!(site("news.bbc.co.uk"), "bbc.co.uk");
        assert_eq!(site("esempio.com.br:8080"), "esempio.com.br");
        assert_eq!(site("stats.g.doubleclick.net"), "doubleclick.net");
        assert_eq!(site("localhost"), "localhost");
        assert_eq!(site("10.0.0.1"), "10.0.0.1");
    }

    #[test]
    fn matching_against_the_list() {
        let l = list();
        assert!(l.matches(&u("https://www.google-analytics.com/analytics.js")));
        assert!(l.matches(&u("https://stats.g.doubleclick.net/x")));
        assert!(!l.matches(&u("https://ok.doubleclick.net/x")), "exception");
        assert!(l.matches(&u("https://www.facebook.com/tr?id=1&ev=PageView")));
        assert!(!l.matches(&u("https://www.facebook.com/esempio")));
        assert!(l.matches(&u("https://connect.facebook.net/it_IT/fbds.js")));
        assert!(!l.matches(&u("https://connect.facebook.net/it_IT/sdk.js")));
        assert!(!l.matches(&u("https://notgoogle-analytics.com/x")));
        assert_eq!(l.len(), 5);
    }

    #[test]
    fn only_third_parties_and_distinct() {
        let l = list();
        let page = u("https://www.google-analytics.com/blog/");
        let res = vec![
            u("https://www.google-analytics.com/analytics.js"),
            u("https://www.googletagmanager.com/gtag/js?id=G-1"),
            u("https://stats.g.doubleclick.net/a"),
            u("https://td.doubleclick.net/b"),
            u("https://cdn.esempio.it/app.js"),
        ];
        // The site's own script does not count; the two from doubleclick.net count once.
        assert_eq!(found(&page, &res, &l), vec!["doubleclick.net", "googletagmanager.com"]);
    }

    #[test]
    fn gentle_factor() {
        assert_eq!(factor(0.15, -1), 1.0);
        assert_eq!(factor(0.15, 0), 1.0);
        assert_eq!(factor(0.0, 9), 1.0);
        let (a, b, c) = (factor(0.15, 1), factor(0.15, 3), factor(0.15, 10));
        assert!(1.0 > a && a > b && b > c && c > 0.7, "{a} {b} {c}");
        assert!((a - 0.906).abs() < 0.01);
    }

    /// From the HTML page to the count, as in the crawler.
    #[test]
    fn count_on_a_page() {
        let l = List::from_lines(["google-analytics.com", "googletagmanager.com", "hotjar.com", "facebook.com/tr?", "doubleclick.net"]);
        let html = r#"<html><head><title>Notizia</title>
            <script async src="https://www.googletagmanager.com/gtag/js?id=G-1"></script>
            <script>window.dataLayer=[];(function(h){h.src='https://static.hotjar.com/c/hotjar-9.js'})(document)</script>
            <link rel="stylesheet" href="https://cdn.esempio.it/stile.css">
            <link rel="preconnect" href="https://www.google-analytics.com"></head>
            <body><p>Testo della notizia abbastanza lungo da essere una pagina vera.</p>
            <img src="https://www.facebook.com/tr?id=1&ev=PageView" width="1" height="1">
            <img src="https://www.facebook.com/images/logo.png">
            <iframe src="https://www.youtube.com/embed/abc"></iframe>
            <a href="https://doubleclick.net/link">un link non è una risorsa</a></body></html>"#;
        let page = u("https://www.esempio.it/notizia");
        let p = crate::parse::parse(html, &page);
        assert_eq!(found(&page, &p.resources, &l), vec!["facebook.com", "google-analytics.com", "googletagmanager.com", "hotjar.com"]);
        // A clean page: zero trackers, not "unknown".
        let clean = crate::parse::parse(r#"<html><body><p>Solo testo.</p><img src="/logo.png"></body></html>"#, &page);
        assert!(found(&page, &clean.resources, &l).is_empty());
    }
}
