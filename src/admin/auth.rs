// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Administration password. It is set from the command line
//! (`scandaglio password`): only the Argon2id hash is kept in the data folder,
//! readable by the owner only. With a password set every page asks for a
//! login (session in an HttpOnly, SameSite=Strict cookie, valid for
//! admin.session_hours); failed attempts are limited with increasing waits.
//! Without a password the administration stays open only on a local address;
//! with admin.allow_remote it only shows how to set one.

use super::AdminState;
use crate::i18n::L;
use crate::web::esc;
use argon2::password_hash::{PasswordHash, PasswordHasher, PasswordVerifier, SaltString};
use argon2::Argon2;
use axum::extract::{ConnectInfo, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{Html, IntoResponse, Redirect, Response};
use axum::Form;
use std::collections::HashMap;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// File with the password hash, in the data folder.
pub const FILE: &str = "admin-password";
/// Session cookie.
const COOKIE: &str = "scandaglio_admin";
/// Pages reachable without a session.
const OPEN: [&str; 3] = ["/login", "/favicon.svg", "/logout"];

pub fn file(data: &Path) -> PathBuf {
    data.join(FILE)
}

/// The stored hash, if any.
pub fn stored(data: &Path) -> Option<String> {
    std::fs::read_to_string(file(data)).ok().map(|s| s.trim().to_string()).filter(|s| s.starts_with("$argon2"))
}

fn random_bytes<const N: usize>() -> [u8; N] {
    use std::io::Read;
    let mut buf = [0u8; N];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut buf)).is_err() {
        // Unlikely fallback: clock and process id, mixed.
        let seed = format!("{:?}{}{:?}", std::time::SystemTime::now(), std::process::id(), Instant::now());
        for (i, b) in buf.iter_mut().enumerate() {
            *b = (crate::text::fnv64(&format!("{seed}{i}")) & 0xff) as u8;
        }
    }
    buf
}

/// Argon2id hash (with the library's recommended parameters) of a password.
pub fn hash(password: &str) -> anyhow::Result<String> {
    let salt = SaltString::encode_b64(&random_bytes::<16>()).map_err(|e| anyhow::anyhow!("salt: {e}"))?;
    let h = Argon2::default().hash_password(password.as_bytes(), &salt).map_err(|e| anyhow::anyhow!("hash: {e}"))?;
    Ok(h.to_string())
}

/// Does the password match the hash?
pub fn verify(password: &str, phc: &str) -> bool {
    PasswordHash::new(phc).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
}

/// Saves the hash, readable by the owner only.
pub fn store(data: &Path, phc: &str) -> anyhow::Result<()> {
    std::fs::create_dir_all(data)?;
    let path = file(data);
    let tmp = path.with_extension("part");
    std::fs::write(&tmp, format!("{phc}\n"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, &path)?;
    Ok(())
}

/// `scandaglio password`: asks for the new password twice without echoing it (or
/// reads it from a line of stdin, for scripts) and saves its hash.
/// `remove` removes the password.
pub fn set_from_terminal(data: &Path, remove: bool) -> anyhow::Result<()> {
    use std::io::IsTerminal;
    if remove {
        match std::fs::remove_file(file(data)) {
            Ok(()) => println!("administration password removed"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => println!("no password to remove"),
            Err(e) => return Err(e.into()),
        }
        return Ok(());
    }
    let pw = if std::io::stdin().is_terminal() {
        let a = rpassword::prompt_password("New administration password: ")?;
        let b = rpassword::prompt_password("Repeat it: ")?;
        anyhow::ensure!(a == b, "the two passwords do not match: nothing changed");
        a
    } else {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        line.trim_end_matches(['\n', '\r']).to_string()
    };
    anyhow::ensure!(pw.chars().count() >= 10, "the password must be at least 10 characters long: nothing changed");
    store(data, &hash(&pw)?)?;
    println!("administration password set ({}); open sessions must log in again", file(data).display());
    Ok(())
}

/// Open sessions and failed attempts, in memory.
#[derive(Default)]
pub struct Sessions {
    /// token → (expiry, hash valid when it was opened)
    open: Mutex<HashMap<String, (Instant, String)>>,
    /// client → (failed attempts, locked until)
    fails: Mutex<HashMap<String, (u32, Instant)>>,
}

impl Sessions {
    fn create(&self, phc: &str) -> String {
        let hours = crate::config::current().admin.session_hours.clamp(1, 24 * 30);
        let tok: String = random_bytes::<32>().iter().map(|b| format!("{b:02x}")).collect();
        let mut g = self.open.lock().unwrap_or_else(|e| e.into_inner());
        let now = Instant::now();
        g.retain(|_, (exp, _)| *exp > now);
        g.insert(tok.clone(), (now + Duration::from_secs(hours * 3600), phc.to_string()));
        tok
    }

    /// Is the session valid (not expired, and the password has not changed since)?
    fn valid(&self, tok: &str, phc: &str) -> bool {
        let g = self.open.lock().unwrap_or_else(|e| e.into_inner());
        g.get(tok).is_some_and(|(exp, h)| *exp > Instant::now() && h == phc)
    }

    fn end(&self, tok: &str) {
        self.open.lock().unwrap_or_else(|e| e.into_inner()).remove(tok);
    }

    /// Seconds to wait before the next attempt, if locked.
    fn wait(&self, who: &str) -> Option<u64> {
        let g = self.fails.lock().unwrap_or_else(|e| e.into_inner());
        let (_, until) = g.get(who)?;
        let now = Instant::now();
        (*until > now).then(|| (*until - now).as_secs().max(1))
    }

    /// A failed attempt: from the third on, waits that double (up to 15 minutes).
    fn failed(&self, who: &str) {
        let mut g = self.fails.lock().unwrap_or_else(|e| e.into_inner());
        let e = g.entry(who.to_string()).or_insert((0, Instant::now()));
        e.0 += 1;
        if e.0 >= 3 {
            let secs = (2u64 << (e.0 - 3).min(9)).min(900);
            e.1 = Instant::now() + Duration::from_secs(secs);
        }
    }

    fn succeeded(&self, who: &str) {
        self.fails.lock().unwrap_or_else(|e| e.into_inner()).remove(who);
    }
}

/// Who is making the request, to count attempts: behind a trusted proxy
/// (server.trust_proxy) the first address of X-Forwarded-For, otherwise the
/// connection's (an X-Forwarded-For written by anyone does not count).
fn who(headers: &HeaderMap, peer: Option<SocketAddr>) -> String {
    let forwarded = crate::config::current().server.trust_proxy;
    headers
        .get("x-forwarded-for")
        .filter(|_| forwarded)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.split(',').next())
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
        .or_else(|| peer.map(|p| p.ip().to_string()))
        .unwrap_or_else(|| "?".into())
}

fn cookie_value(headers: &HeaderMap) -> Option<String> {
    let raw = headers.get(header::COOKIE)?.to_str().ok()?;
    raw.split(';').find_map(|c| c.trim().strip_prefix(&format!("{COOKIE}=")).map(str::to_string))
}

fn secure(headers: &HeaderMap) -> bool {
    headers.get("x-forwarded-proto").and_then(|v| v.to_str().ok()) == Some("https") || !crate::config::current().server.tls_cert.trim().is_empty()
}

fn set_cookie(headers: &HeaderMap, value: &str, max_age: u64) -> String {
    let base = super::base_path();
    let path = if base.is_empty() { "/".to_string() } else { base };
    format!("{COOKIE}={value}; Path={path}; Max-Age={max_age}; HttpOnly; SameSite=Strict{}", if secure(headers) { "; Secure" } else { "" })
}

/// Checks every request: without a password set, open only if local;
/// with a password, a valid session is required (otherwise the login page).
pub async fn guard(State(state): State<Arc<AdminState>>, req: Request, next: Next) -> Response {
    let path = req.uri().path().to_string();
    let phc = stored(&state.ctx.data);
    let Some(phc) = phc else {
        if crate::config::current().admin.allow_remote {
            if path == "/favicon.svg" {
                return next.run(req).await;
            }
            let l = super::ui::Ui::from(req.headers()).l;
            return (StatusCode::SERVICE_UNAVAILABLE, Html(locked_page(l))).into_response();
        }
        return next.run(req).await;
    };
    if OPEN.contains(&path.as_str()) {
        return next.run(req).await;
    }
    if cookie_value(req.headers()).is_some_and(|t| state.sessions.valid(&t, &phc)) {
        return next.run(req).await;
    }
    let target = req.uri().path_and_query().map(|p| p.as_str().to_string()).unwrap_or_else(|| "/".into());
    Redirect::to(&format!("/login?dopo={}", crate::web::enc(&target))).into_response()
}

/// Page shown when the administration is reachable from outside without a password.
fn locked_page(l: L) -> String {
    page(
        l,
        &format!(
            r#"<h1>{}</h1><p>{}</p><pre>scandaglio password</pre><p>{}</p><pre>docker compose exec admin /opt/scandaglio/entrypoint.sh password</pre>"#,
            esc(l.t("admin.auth.locked_title")),
            esc(l.t("admin.auth.locked_p")),
            esc(l.t("admin.auth.locked_docker")),
        ),
    )
}

/// Simple page (login, lock), without the sidebar.
fn page(l: L, body: &str) -> String {
    format!(
        r#"<!DOCTYPE html><html lang="{}"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><meta name="color-scheme" content="light dark">
<link rel="icon" type="image/svg+xml" href="/favicon.svg"><title>{} · Scandaglio</title><style>{}{}</style></head>
<body class="admin auth"><main class="authbox"><div class="brandline"><span class="brand">{}Scandaglio</span><span>{}</span></div>{body}</main></body></html>"#,
        l.code(),
        esc(l.t("admin.auth.title")),
        super::layout::PUBLIC_CSS,
        super::layout::ADMIN_CSS,
        crate::web::BRAND_SVG,
        esc(l.t("admin.shell.brand")),
    )
}

#[derive(serde::Deserialize)]
pub struct LoginQuery {
    dopo: Option<String>,
    err: Option<String>,
}

/// Where to return after login: internal paths only.
fn safe_next(n: Option<&str>) -> String {
    n.filter(|p| p.starts_with('/') && !p.starts_with("//") && !p.contains('\\')).unwrap_or("/").to_string()
}

pub async fn login_page(headers: HeaderMap, axum::extract::Query(q): axum::extract::Query<LoginQuery>) -> Html<String> {
    let l = super::ui::Ui::from(&headers).l;
    let msg = match q.err.as_deref() {
        Some("wait") => format!(r#"<p class="flash err" role="alert">{}</p>"#, esc(l.t("admin.auth.wait"))),
        Some(_) => format!(r#"<p class="flash err" role="alert">{}</p>"#, esc(l.t("admin.auth.wrong"))),
        None => String::new(),
    };
    Html(page(
        l,
        &format!(
            r#"<h1>{}</h1>{msg}<form method="post" action="/login" class="stack-form"><input type="hidden" name="dopo" value="{}">
<label for="pw">{}</label><input id="pw" name="pw" type="password" autocomplete="current-password" autofocus required>
<button class="btn primary" type="submit">{}</button></form><p class="muted small">{}</p>"#,
            esc(l.t("admin.auth.title")),
            esc(&safe_next(q.dopo.as_deref())),
            esc(l.t("admin.auth.password")),
            esc(l.t("admin.auth.enter")),
            esc(l.t("admin.auth.hint")),
        ),
    ))
}

#[derive(serde::Deserialize)]
pub struct LoginForm {
    pw: String,
    dopo: Option<String>,
}

pub async fn login(State(state): State<Arc<AdminState>>, ConnectInfo(peer): ConnectInfo<SocketAddr>, headers: HeaderMap, Form(f): Form<LoginForm>) -> Response {
    let next = safe_next(f.dopo.as_deref());
    let back = |err: &str| Redirect::to(&format!("/login?err={err}&dopo={}", crate::web::enc(&next))).into_response();
    // Only from this page (like the other forms): no logins from other sites.
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    let origin = headers.get(header::ORIGIN).or_else(|| headers.get(header::REFERER)).and_then(|v| v.to_str().ok()).unwrap_or("");
    if origin.split("://").nth(1).and_then(|r| r.split('/').next()) != Some(host) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let who = who(&headers, Some(peer));
    if state.sessions.wait(&who).is_some() {
        return back("wait");
    }
    let Some(phc) = stored(&state.ctx.data) else { return Redirect::to("/").into_response() };
    // The hash computation (a few tens of milliseconds) off the async runtime.
    let (pw, phc2) = (f.pw, phc.clone());
    let ok = tokio::task::spawn_blocking(move || verify(&pw, &phc2)).await.unwrap_or(false);
    if !ok {
        state.sessions.failed(&who);
        tracing::warn!("administration login refused from {who}");
        return back("wrong");
    }
    state.sessions.succeeded(&who);
    let tok = state.sessions.create(&phc);
    let hours = crate::config::current().admin.session_hours.clamp(1, 24 * 30);
    let mut resp = Redirect::to(&next).into_response();
    if let Ok(v) = set_cookie(&headers, &tok, hours * 3600).parse() {
        resp.headers_mut().insert(header::SET_COOKIE, v);
    }
    resp
}

pub async fn logout(State(state): State<Arc<AdminState>>, headers: HeaderMap) -> Response {
    if let Some(t) = cookie_value(&headers) {
        state.sessions.end(&t);
    }
    let mut resp = Redirect::to("/login").into_response();
    if let Ok(v) = set_cookie(&headers, "", 0).parse() {
        resp.headers_mut().insert(header::SET_COOKIE, v);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hash_and_verify() {
        let h = hash("una password lunga").unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(verify("una password lunga", &h));
        assert!(!verify("un'altra password", &h));
        assert!(!verify("qualsiasi", "non è un'impronta"));
        // The salt changes: two hashes of the same password differ.
        assert_ne!(h, hash("una password lunga").unwrap());
    }

    #[test]
    fn sessions_and_attempts() {
        let s = Sessions::default();
        let t = s.create("$argon2id$x");
        assert!(s.valid(&t, "$argon2id$x"));
        assert!(!s.valid(&t, "$argon2id$cambiata"), "changing the password closes the sessions");
        s.end(&t);
        assert!(!s.valid(&t, "$argon2id$x"));
        s.failed("1.2.3.4");
        s.failed("1.2.3.4");
        assert!(s.wait("1.2.3.4").is_none(), "two failures: no wait");
        s.failed("1.2.3.4");
        assert!(s.wait("1.2.3.4").is_some(), "from the third failure there is a wait");
        s.succeeded("1.2.3.4");
        assert!(s.wait("1.2.3.4").is_none());
    }

    #[test]
    fn next_only_internal() {
        assert_eq!(safe_next(Some("/jobs?x=1")), "/jobs?x=1");
        assert_eq!(safe_next(Some("https://altro.it/")), "/");
        assert_eq!(safe_next(Some("//altro.it/")), "/");
        assert_eq!(safe_next(None), "/");
    }

    #[test]
    fn file_readable_by_owner_only() {
        let dir = std::env::temp_dir().join(format!("scandaglio-auth-{}", std::process::id()));
        store(&dir, &hash("una password lunga").unwrap()).unwrap();
        assert!(stored(&dir).is_some());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(file(&dir)).unwrap().permissions().mode() & 0o777, 0o600);
        }
        let _ = std::fs::remove_dir_all(dir);
    }
}
