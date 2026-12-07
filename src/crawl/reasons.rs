// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Why an address did not make it into the store: codes saved in the skips
//! table and shown (translated) by the admin panel. Format: code[:detail].

use super::Crawler;
use crate::store::DbMsg;

/// The page asks not to be indexed (meta robots noindex).
pub(crate) const NOINDEX: &str = "noindex";
/// Text too short to be useful.
pub(crate) const SHORT: &str = "short";
/// Page limit (total or per site) reached.
pub(crate) const LIMIT: &str = "limit";
/// Disallowed by robots.txt.
pub(crate) const ROBOTS: &str = "robots";
/// The site does not respond (robots.txt unreachable).
pub(crate) const UNREACHABLE: &str = "unreachable";
/// Not an HTML page nor a readable document, or too large.
pub(crate) const NOT_HTML: &str = "not_html";
/// The same page already arrived from another address (redirect).
pub(crate) const DUPLICATE: &str = "duplicate";
/// The page declares another address as canonical, fetched in its place.
pub(crate) const CANONICAL: &str = "canonical";
/// The page immediately redirects to another (meta refresh).
pub(crate) const REFRESH: &str = "refresh";

/// Code for an HTTP response other than 200.
pub(crate) fn http(status: u16) -> String {
    format!("http:{status}")
}

/// Code for a network error: dns, timeout, connect or other.
pub(crate) fn network(err: &str) -> String {
    let e = err.to_lowercase();
    let kind = if e.contains("dns") || e.contains("resolve") || e.contains("lookup") {
        "dns"
    } else if e.contains("timed out") || e.contains("timeout") {
        "timeout"
    } else if e.contains("connect") {
        "connect"
    } else {
        "other"
    };
    format!("network:{kind}")
}

impl Crawler {
    /// Records why the address `id` was not stored.
    pub(crate) fn why(&self, id: i64, reason: impl Into<String>) {
        let _ = self.db.send(DbMsg::Reason { id, reason: reason.into() });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes() {
        assert_eq!(http(404), "http:404");
        assert_eq!(network("error sending request: dns error: failed to lookup address"), "network:dns");
        assert_eq!(network("operation timed out"), "network:timeout");
    }
}
