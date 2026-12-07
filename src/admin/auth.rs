// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Password dell'amministrazione. Si imposta da riga di comando
//! (`scandaglio password`): nella cartella dei dati resta solo l'impronta
//! Argon2id, leggibile dal solo proprietario. Con la password impostata ogni
//! pagina chiede l'accesso (sessione in un cookie HttpOnly e SameSite=Strict,
//! valida admin.session_hours); i tentativi sbagliati sono limitati con attese
//! crescenti. Senza password l'amministrazione resta aperta solo su un indirizzo
//! locale; con admin.allow_remote mostra soltanto come impostarla.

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

/// File con l'impronta della password, nella cartella dei dati.
pub const FILE: &str = "admin-password";
/// Cookie della sessione.
const COOKIE: &str = "scandaglio_admin";
/// Pagine raggiungibili senza sessione.
const OPEN: [&str; 3] = ["/accesso", "/favicon.svg", "/esci"];

pub fn file(data: &Path) -> PathBuf {
    data.join(FILE)
}

/// L'impronta salvata, se c'è.
pub fn stored(data: &Path) -> Option<String> {
    std::fs::read_to_string(file(data)).ok().map(|s| s.trim().to_string()).filter(|s| s.starts_with("$argon2"))
}

fn random_bytes<const N: usize>() -> [u8; N] {
    use std::io::Read;
    let mut buf = [0u8; N];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| f.read_exact(&mut buf)).is_err() {
        // Ripiego improbabile: orologio e processo, mescolati.
        let seed = format!("{:?}{}{:?}", std::time::SystemTime::now(), std::process::id(), Instant::now());
        for (i, b) in buf.iter_mut().enumerate() {
            *b = (crate::text::fnv64(&format!("{seed}{i}")) & 0xff) as u8;
        }
    }
    buf
}

/// Impronta Argon2id (parametri raccomandati della libreria) di una password.
pub fn hash(password: &str) -> anyhow::Result<String> {
    let salt = SaltString::encode_b64(&random_bytes::<16>()).map_err(|e| anyhow::anyhow!("sale: {e}"))?;
    let h = Argon2::default().hash_password(password.as_bytes(), &salt).map_err(|e| anyhow::anyhow!("impronta: {e}"))?;
    Ok(h.to_string())
}

/// La password corrisponde all'impronta?
pub fn verify(password: &str, phc: &str) -> bool {
    PasswordHash::new(phc).is_ok_and(|h| Argon2::default().verify_password(password.as_bytes(), &h).is_ok())
}

/// Salva l'impronta, leggibile dal solo proprietario.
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

/// `scandaglio password`: chiede la nuova password due volte senza mostrarla (o
/// la legge da una riga di stdin, per gli script) e ne salva l'impronta.
/// `remove` toglie la password.
pub fn set_from_terminal(data: &Path, remove: bool) -> anyhow::Result<()> {
    use std::io::IsTerminal;
    if remove {
        match std::fs::remove_file(file(data)) {
            Ok(()) => println!("password dell'amministrazione tolta"),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => println!("nessuna password da togliere"),
            Err(e) => return Err(e.into()),
        }
        return Ok(());
    }
    let pw = if std::io::stdin().is_terminal() {
        let a = rpassword::prompt_password("Nuova password dell'amministrazione: ")?;
        let b = rpassword::prompt_password("Ripetila: ")?;
        anyhow::ensure!(a == b, "le due password non coincidono: nessuna modifica");
        a
    } else {
        let mut line = String::new();
        std::io::stdin().read_line(&mut line)?;
        line.trim_end_matches(['\n', '\r']).to_string()
    };
    anyhow::ensure!(pw.chars().count() >= 10, "la password deve avere almeno 10 caratteri: nessuna modifica");
    store(data, &hash(&pw)?)?;
    println!("password dell'amministrazione impostata ({}); le sessioni aperte vanno rifatte", file(data).display());
    Ok(())
}

/// Sessioni aperte e tentativi sbagliati, in memoria.
#[derive(Default)]
pub struct Sessions {
    /// gettone → (scadenza, impronta valida quando è stata aperta)
    open: Mutex<HashMap<String, (Instant, String)>>,
    /// chi tenta → (tentativi sbagliati, bloccato fino a)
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

    /// La sessione è valida (non scaduta, e la password non è cambiata da allora)?
    fn valid(&self, tok: &str, phc: &str) -> bool {
        let g = self.open.lock().unwrap_or_else(|e| e.into_inner());
        g.get(tok).is_some_and(|(exp, h)| *exp > Instant::now() && h == phc)
    }

    fn end(&self, tok: &str) {
        self.open.lock().unwrap_or_else(|e| e.into_inner()).remove(tok);
    }

    /// Secondi di attesa prima del prossimo tentativo, se bloccato.
    fn wait(&self, who: &str) -> Option<u64> {
        let g = self.fails.lock().unwrap_or_else(|e| e.into_inner());
        let (_, until) = g.get(who)?;
        let now = Instant::now();
        (*until > now).then(|| (*until - now).as_secs().max(1))
    }

    /// Un tentativo sbagliato: dal terzo, attese che raddoppiano (fino a 15 minuti).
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

/// Chi fa la richiesta, per contare i tentativi: dietro un proxy fidato
/// (server.trust_proxy) il primo indirizzo di X-Forwarded-For, altrimenti quello
/// della connessione (un X-Forwarded-For scritto da chiunque non conta).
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

/// Controlla ogni richiesta: senza password impostata, aperta solo se locale;
/// con la password, serve una sessione valida (altrimenti la pagina di accesso).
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
    Redirect::to(&format!("/accesso?dopo={}", crate::web::enc(&target))).into_response()
}

/// Pagina mostrata quando l'amministrazione è raggiungibile da fuori senza password.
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

/// Pagina semplice (accesso, blocco), senza la barra laterale.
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

/// Dove tornare dopo l'accesso: solo percorsi interni.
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
            r#"<h1>{}</h1>{msg}<form method="post" action="/accesso" class="stack-form"><input type="hidden" name="dopo" value="{}">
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
    let back = |err: &str| Redirect::to(&format!("/accesso?err={err}&dopo={}", crate::web::enc(&next))).into_response();
    // Solo da questa pagina (come gli altri moduli): niente accessi da altri siti.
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
    // Il calcolo dell'impronta (qualche decina di millisecondi) fuori dal runtime.
    let (pw, phc2) = (f.pw, phc.clone());
    let ok = tokio::task::spawn_blocking(move || verify(&pw, &phc2)).await.unwrap_or(false);
    if !ok {
        state.sessions.failed(&who);
        tracing::warn!("accesso all'amministrazione rifiutato da {who}");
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
    let mut resp = Redirect::to("/accesso").into_response();
    if let Ok(v) = set_cookie(&headers, "", 0).parse() {
        resp.headers_mut().insert(header::SET_COOKIE, v);
    }
    resp
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn impronta_e_verifica() {
        let h = hash("una password lunga").unwrap();
        assert!(h.starts_with("$argon2id$"));
        assert!(verify("una password lunga", &h));
        assert!(!verify("un'altra password", &h));
        assert!(!verify("qualsiasi", "non è un'impronta"));
        // Il sale cambia: due impronte della stessa password sono diverse.
        assert_ne!(h, hash("una password lunga").unwrap());
    }

    #[test]
    fn sessioni_e_tentativi() {
        let s = Sessions::default();
        let t = s.create("$argon2id$x");
        assert!(s.valid(&t, "$argon2id$x"));
        assert!(!s.valid(&t, "$argon2id$cambiata"), "cambiare la password chiude le sessioni");
        s.end(&t);
        assert!(!s.valid(&t, "$argon2id$x"));
        s.failed("1.2.3.4");
        s.failed("1.2.3.4");
        assert!(s.wait("1.2.3.4").is_none(), "due errori: nessuna attesa");
        s.failed("1.2.3.4");
        assert!(s.wait("1.2.3.4").is_some(), "dal terzo errore si aspetta");
        s.succeeded("1.2.3.4");
        assert!(s.wait("1.2.3.4").is_none());
    }

    #[test]
    fn ritorno_solo_interno() {
        assert_eq!(safe_next(Some("/lavori?x=1")), "/lavori?x=1");
        assert_eq!(safe_next(Some("https://altro.it/")), "/");
        assert_eq!(safe_next(Some("//altro.it/")), "/");
        assert_eq!(safe_next(None), "/");
    }

    #[test]
    fn file_leggibile_dal_proprietario() {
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
