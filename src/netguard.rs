// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! No requests to the internal network. The crawler, the thumbnails and the
//! images job fetch URLs that come from outside (links in pages, suggestions
//! from the public form): without a check, a link such as
//! http://127.0.0.1:8078/ or http://192.168.1.1/ would make the server fetch
//! pages from the internal network and put them in the index (SSRF). Internal
//! addresses are rejected twice: those written as numbers (or "localhost")
//! directly in the URL, and the others when the name is resolved, including
//! after a redirect. crawl.allow_private_hosts disables the check, for those who
//! deliberately want to index their own network.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use url::{Host, Url};

/// Is the check active (crawl.allow_private_hosts off)?
fn active() -> bool {
    !crate::config::current().crawl.allow_private_hosts
}

fn public_v4(a: Ipv4Addr) -> bool {
    let o = a.octets();
    !(a.is_private()
        || a.is_loopback()
        || a.is_link_local()
        || a.is_broadcast()
        || a.is_documentation()
        || a.is_unspecified()
        || a.is_multicast()
        || o[0] == 0
        // 100.64.0.0/10 (CGNAT), 192.0.0.0/24, 198.18.0.0/15 (benchmarking), 240.0.0.0/4
        || (o[0] == 100 && (o[1] & 0xc0) == 64)
        || (o[0] == 192 && o[1] == 0 && o[2] == 0)
        || (o[0] == 198 && (o[1] & 0xfe) == 18)
        || o[0] >= 240)
}

fn public_v6(a: Ipv6Addr) -> bool {
    if let Some(v4) = a.to_ipv4_mapped() {
        return public_v4(v4);
    }
    let s = a.segments();
    // 64:ff9b::/96 (NAT64): the embedded IPv4 address is what counts.
    if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
        return public_v4(Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8));
    }
    !(a.is_loopback()
        || a.is_unspecified()
        || a.is_multicast()
        || (s[0] & 0xfe00) == 0xfc00 // fc00::/7, unique local addresses
        || (s[0] & 0xffc0) == 0xfe80 // fe80::/10, link-local
        || (s[0] & 0xffc0) == 0xfec0 // fec0::/10, site-local (deprecated)
        || (s[0] == 0x2001 && s[1] == 0x0db8)) // documentation
}

/// Is the address reachable on the internet (not on the internal network)?
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => public_v4(a),
        IpAddr::V6(a) => public_v6(a),
    }
}

/// Can the URL be fetched? Rejects internal-network numbers and local names
/// written in the URL; for other names, resolution decides.
pub fn url_allowed(u: &Url) -> bool {
    if !active() {
        return true;
    }
    match u.host() {
        Some(Host::Ipv4(a)) => public_v4(a),
        Some(Host::Ipv6(a)) => public_v6(a),
        Some(Host::Domain(d)) => {
            let d = d.trim_end_matches('.').to_ascii_lowercase();
            !(d == "localhost" || d.ends_with(".localhost") || d.ends_with(".local") || d.ends_with(".internal") || d.ends_with(".home.arpa"))
        }
        None => false,
    }
}

/// Name resolution that keeps only public addresses.
struct PublicOnly;

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let all: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            let ok: Vec<SocketAddr> = all.into_iter().filter(|a| is_public(a.ip())).collect();
            if ok.is_empty() {
                return Err(format!("{host}: internal network address, not fetched").into());
            }
            Ok(Box::new(ok.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// Adds the check to a client (if active).
pub fn guard(b: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    if active() { b.dns_resolver(Arc::new(PublicOnly)) } else { b }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn internal_addresses_rejected() {
        for ip in ["127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "224.0.0.1", "::1", "fe80::1", "fd00::1", "::ffff:127.0.0.1", "64:ff9b::7f00:1"] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["93.184.216.34", "8.8.8.8", "2606:4700::1111", "64:ff9b::808:808"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn addresses_in_urls() {
        let ok = |s: &str| url_allowed(&Url::parse(s).unwrap());
        assert!(ok("https://www.esempio.it/pagina"));
        assert!(!ok("http://127.0.0.1:8078/configurazione"));
        assert!(!ok("http://[::1]/"));
        assert!(!ok("http://192.168.1.1/"));
        assert!(!ok("http://localhost:11434/"));
        assert!(!ok("http://stampante.local/"));
        assert!(!ok("http://169.254.169.254/latest/meta-data/"));
    }
}
