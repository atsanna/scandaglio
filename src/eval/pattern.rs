// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Expected results: an exact URL, the beginning of a URL or a whole site,
//! with a grade from 1 to 3. The comparison ignores small differences between
//! URLs: http or https, a leading "www.", trailing slash, fragment (#…),
//! uppercase letters in the host name, characters written as %C3%A0.

use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// A specific page.
    Url,
    /// All pages whose URL starts like this.
    Prefix,
    /// All pages of the site, subdomains included.
    Host,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Host, Kind::Url, Kind::Prefix];

    /// Name in the judgments file (and in forms).
    pub fn key(self) -> &'static str {
        match self {
            Kind::Url => "url",
            Kind::Prefix => "prefix",
            Kind::Host => "host",
        }
    }

    pub fn from_key(s: &str) -> Option<Kind> {
        Kind::ALL.into_iter().find(|k| k.key() == s)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Expected {
    pub kind: Kind,
    pub value: String,
    /// 1 useful, 2 very useful, 3 the right answer.
    pub grade: u8,
}

/// Decodes %XX sequences (bytes that are invalid UTF-8 stay as they are).
fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Host name without "www." and without the port, lowercased.
fn norm_host(h: &str) -> String {
    let h = h.trim().trim_end_matches('.').to_lowercase();
    let h = h.split(':').next().unwrap_or("");
    h.strip_prefix("www.").unwrap_or(h).to_string()
}

/// Comparable form of a URL: "host/path?query", without scheme, "www.",
/// fragment and trailing slashes of the path.
pub fn norm_url(u: &str) -> String {
    let u = u.trim();
    let u = u.split('#').next().unwrap_or("");
    let rest = match u.find("://") {
        Some(i) => &u[i + 3..],
        None => u,
    };
    let cut = rest.find(['/', '?']).unwrap_or(rest.len());
    let (host, tail) = rest.split_at(cut);
    let (path, query) = match tail.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (tail, None),
    };
    let mut out = norm_host(host);
    out.push_str(percent_decode(path).trim_end_matches('/'));
    if let Some(q) = query.filter(|q| !q.is_empty()) {
        out.push('?');
        out.push_str(&percent_decode(q));
    }
    out
}

/// The host of a comparable form (what comes before / or ?).
pub fn host_of(norm: &str) -> &str {
    norm.split(['/', '?']).next().unwrap_or("")
}

impl Expected {
    /// The site the expected result belongs to.
    /// For whole sites a full URL is accepted too ("https://www.a.it/").
    pub fn host(&self) -> String {
        host_of(&norm_url(&self.value)).to_string()
    }

    /// Does the URL `url` of a result satisfy this expected result?
    pub fn matches(&self, url: &str) -> bool {
        let got = norm_url(url);
        match self.kind {
            Kind::Url => got == norm_url(&self.value),
            Kind::Prefix => got.starts_with(&norm_url(&self.value)),
            Kind::Host => {
                let want = self.host();
                let host = host_of(&got);
                !want.is_empty() && (host == want || host.ends_with(&format!(".{want}")))
            }
        }
    }

    /// Short description: "host comune.cagliari.it", "url https://…".
    pub fn describe(&self) -> String {
        format!("{} {}", self.kind.key(), self.value)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(kind: Kind, value: &str) -> Expected {
        Expected { kind, value: value.into(), grade: 3 }
    }

    #[test]
    fn comparable_urls() {
        assert_eq!(norm_url("https://www.Esempio.IT/Pagina/#sopra"), "esempio.it/Pagina");
        assert_eq!(norm_url("http://esempio.it"), "esempio.it");
        assert_eq!(norm_url("esempio.it/"), "esempio.it");
        assert_eq!(norm_url("https://esempio.it:443/a/?x=1"), "esempio.it/a?x=1");
        assert_eq!(norm_url("https://it.wikipedia.org/wiki/Citt%C3%A0"), "it.wikipedia.org/wiki/Città");
        assert_eq!(norm_url("https://it.wikipedia.org/wiki/Città"), "it.wikipedia.org/wiki/Città");
        assert_eq!(norm_url("https://a.it/100%"), "a.it/100%");
        assert_eq!(host_of("a.it/b?c"), "a.it");
    }

    #[test]
    fn exact_url() {
        let p = e(Kind::Url, "https://www.comune.cagliari.it/portale/");
        assert!(p.matches("http://comune.cagliari.it/portale"));
        assert!(p.matches("https://www.comune.cagliari.it/portale/#menu"));
        assert!(!p.matches("https://www.comune.cagliari.it/portale/servizi"));
        assert!(!p.matches("https://comune.cagliari.it/"));
    }

    #[test]
    fn url_prefix() {
        let p = e(Kind::Prefix, "https://docs.python.org/3/");
        assert!(p.matches("https://docs.python.org/3/tutorial/index.html"));
        assert!(p.matches("http://docs.python.org/3"));
        assert!(!p.matches("https://docs.python.org/2/tutorial/"));
    }

    #[test]
    fn whole_site() {
        let p = e(Kind::Host, "comune.cagliari.it");
        assert!(p.matches("https://www.comune.cagliari.it/portale/"));
        assert!(p.matches("https://servizi.comune.cagliari.it/x"));
        assert!(!p.matches("https://comune.cagliari.it.truffa.com/"));
        assert!(!p.matches("https://altrocomune.cagliari.it/"));
        assert!(e(Kind::Host, "www.python.org").matches("https://python.org/"));
        assert!(!e(Kind::Host, "").matches("https://python.org/"));
        assert_eq!(e(Kind::Url, "https://www.a.it/b").host(), "a.it");
        assert_eq!(e(Kind::Host, "WWW.A.IT").host(), "a.it");
        // A site written as a URL works the same.
        assert!(e(Kind::Host, "https://www.python.org/").matches("https://docs.python.org/3/"));
    }

    #[test]
    fn kinds_by_name() {
        for k in Kind::ALL {
            assert_eq!(Kind::from_key(k.key()), Some(k));
        }
        assert_eq!(Kind::from_key("sito"), None);
    }
}
