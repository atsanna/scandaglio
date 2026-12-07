// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Protezioni del server pubblico: limite di ricerche al minuto per indirizzo
//! IP (server.requests_per_minute) e intestazioni di sicurezza su ogni risposta.

use super::state::AppState;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::sync::{Arc, Mutex};
use std::time::Instant;

/// Le pagine che costano lavoro al motore; le miniature e i file statici no.
const LIMITED: &[&str] = &["/search", "/api/search", "/fortunato", "/ai", "/ai/voto", "/cache", "/suggest", "/segnala", "/mappe/cerca", "/mappe/vicino", "/meteo"];

#[derive(Default)]
pub struct RateLimit {
    /// Per indirizzo: inizio del minuto corrente e richieste in quel minuto.
    hits: Mutex<HashMap<IpAddr, (Instant, u32)>>,
}

impl RateLimit {
    fn allow(&self, ip: IpAddr, per_minute: u32) -> bool {
        let mut hits = self.hits.lock().unwrap();
        if hits.len() > 50_000 {
            hits.retain(|_, (t, _)| t.elapsed().as_secs() < 60);
        }
        let e = hits.entry(ip).or_insert((Instant::now(), 0));
        if e.0.elapsed().as_secs() >= 60 {
            *e = (Instant::now(), 0);
        }
        e.1 += 1;
        e.1 <= per_minute
    }
}

/// Indirizzo del visitatore: quello della connessione, o X-Forwarded-For dietro un proxy.
fn client_ip(headers: &HeaderMap, peer: Option<SocketAddr>, trust_proxy: bool) -> Option<IpAddr> {
    if trust_proxy {
        let fwd = headers.get("x-forwarded-for").and_then(|v| v.to_str().ok()).and_then(|v| v.split(',').next()).and_then(|s| s.trim().parse().ok());
        if fwd.is_some() {
            return fwd;
        }
    }
    peer.map(|p| p.ip())
}

pub(crate) async fn rate_limit(State(app): State<Arc<AppState>>, req: Request, next: Next) -> Response {
    let cfg = crate::config::current();
    let limit = cfg.server.requests_per_minute;
    if limit > 0 && LIMITED.contains(&req.uri().path()) {
        let peer = req.extensions().get::<ConnectInfo<SocketAddr>>().map(|c| c.0);
        if let Some(ip) = client_ip(req.headers(), peer, cfg.server.trust_proxy) {
            if !app.limits.allow(ip, limit) {
                let l = super::prefs::Prefs::from_headers(req.headers()).l;
                let mut r = (StatusCode::TOO_MANY_REQUESTS, l.t("error.rate_limited")).into_response();
                r.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
                return r;
            }
        }
    }
    next.run(req).await
}

/// Nessuna risorsa esterna, niente cornici altrui, nessun dato al sito di destinazione.
pub(crate) async fn security_headers(req: Request, next: Next) -> Response {
    let tls = !crate::config::current().server.tls_cert.is_empty();
    let mut r = next.run(req).await;
    let h = r.headers_mut();
    let set = |h: &mut HeaderMap, k: &'static str, v: &'static str| {
        h.entry(k).or_insert(HeaderValue::from_static(v));
    };
    set(h, "x-content-type-options", "nosniff");
    set(h, "referrer-policy", "no-referrer");
    set(h, "x-frame-options", "DENY");
    set(h, "permissions-policy", "camera=(), microphone=(), geolocation=(self), interest-cohort=()");
    set(
        h,
        "content-security-policy",
        "default-src 'self'; img-src 'self' data: blob:; worker-src 'self' blob:; child-src blob:; style-src 'self' 'unsafe-inline'; script-src 'self' 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'; base-uri 'none'",
    );
    if tls {
        set(h, "strict-transport-security", "max-age=31536000");
    }
    r
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn limite_al_minuto() {
        let l = RateLimit::default();
        let ip: IpAddr = "10.0.0.1".parse().unwrap();
        assert!((0..3).all(|_| l.allow(ip, 3)));
        assert!(!l.allow(ip, 3));
        assert!(l.allow("10.0.0.2".parse().unwrap(), 3));
    }

    #[test]
    fn indirizzo_dietro_proxy() {
        let mut h = HeaderMap::new();
        h.insert("x-forwarded-for", HeaderValue::from_static("203.0.113.9, 10.0.0.1"));
        let peer: SocketAddr = "127.0.0.1:5000".parse().unwrap();
        assert_eq!(client_ip(&h, Some(peer), true), Some("203.0.113.9".parse().unwrap()));
        assert_eq!(client_ip(&h, Some(peer), false), Some(peer.ip()));
    }
}
