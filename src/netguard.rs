// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Niente richieste verso la rete interna. Il crawler, le miniature e il lavoro
//! delle immagini scaricano indirizzi che vengono da fuori (link delle pagine,
//! segnalazioni del modulo pubblico): senza controllo, un link come
//! http://127.0.0.1:8078/ o http://192.168.1.1/ farebbe scaricare dal server
//! pagine della rete interna e le metterebbe nell'indice (SSRF). Gli indirizzi
//! interni si scartano due volte: quelli scritti come numero (o «localhost») già
//! nell'indirizzo, gli altri quando il nome si risolve, anche dopo un
//! reindirizzamento. crawl.allow_private_hosts toglie il controllo, per chi vuole
//! indicizzare apposta la propria rete.

use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use url::{Host, Url};

/// Il controllo è attivo (crawl.allow_private_hosts spento)?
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
        // 100.64.0.0/10 (CGNAT), 192.0.0.0/24, 198.18.0.0/15 (prove), 240.0.0.0/4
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
    // 64:ff9b::/96 (NAT64): conta l'indirizzo IPv4 dentro.
    if s[0] == 0x64 && s[1] == 0xff9b && s[2..6] == [0, 0, 0, 0] {
        return public_v4(Ipv4Addr::new((s[6] >> 8) as u8, s[6] as u8, (s[7] >> 8) as u8, s[7] as u8));
    }
    !(a.is_loopback()
        || a.is_unspecified()
        || a.is_multicast()
        || (s[0] & 0xfe00) == 0xfc00 // fc00::/7, indirizzi locali unici
        || (s[0] & 0xffc0) == 0xfe80 // fe80::/10, link-local
        || (s[0] & 0xffc0) == 0xfec0 // fec0::/10, site-local (vecchio)
        || (s[0] == 0x2001 && s[1] == 0x0db8)) // documentazione
}

/// Un indirizzo raggiungibile su internet (non della rete interna)?
pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => public_v4(a),
        IpAddr::V6(a) => public_v6(a),
    }
}

/// L'indirizzo si può scaricare? Scarta i numeri della rete interna e i nomi
/// locali scritti nell'indirizzo; per gli altri nomi decide la risoluzione.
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

/// Risoluzione dei nomi che tiene solo gli indirizzi pubblici.
struct PublicOnly;

impl reqwest::dns::Resolve for PublicOnly {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let host = name.as_str().to_string();
        Box::pin(async move {
            let all: Vec<SocketAddr> = tokio::net::lookup_host((host.as_str(), 0)).await?.collect();
            let ok: Vec<SocketAddr> = all.into_iter().filter(|a| is_public(a.ip())).collect();
            if ok.is_empty() {
                return Err(format!("{host}: indirizzo della rete interna, non scaricato").into());
            }
            Ok(Box::new(ok.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// Aggiunge il controllo a un client (se attivo).
pub fn guard(b: reqwest::ClientBuilder) -> reqwest::ClientBuilder {
    if active() { b.dns_resolver(Arc::new(PublicOnly)) } else { b }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn indirizzi_interni_scartati() {
        for ip in ["127.0.0.1", "10.1.2.3", "172.16.0.1", "192.168.1.1", "169.254.169.254", "100.64.0.1", "0.0.0.0", "224.0.0.1", "::1", "fe80::1", "fd00::1", "::ffff:127.0.0.1", "64:ff9b::7f00:1"] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
        for ip in ["93.184.216.34", "8.8.8.8", "2606:4700::1111", "64:ff9b::808:808"] {
            assert!(is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn indirizzi_nelle_url() {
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
