//! Lavori lanciati dall'amministrazione: crawl e indicizzazione, come processi
//! separati dello stesso eseguibile, con il registro in data/logs/.

use super::layout::{check_post, flash, fmt_duration, fmt_time, shell, token_field};
use super::{AdminState, Context};
use crate::web::esc;
use anyhow::{Context as _, Result};
use axum::extract::{Form, Query, State};
use axum::http::HeaderMap;
use axum::response::{Html, IntoResponse, Redirect, Response};
use serde::Deserialize;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

struct Running {
    label: String,
    child: Child,
    started: i64,
    log: PathBuf,
    /// Dopo un crawl riuscito, ricostruisci l'indice.
    then_index: bool,
}

pub struct Finished {
    label: String,
    started: i64,
    ended: i64,
    ok: bool,
    log: PathBuf,
}

#[derive(Default)]
pub struct Jobs {
    running: Option<Running>,
    history: Vec<Finished>,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

impl Jobs {
    pub fn running_label(&self) -> Option<String> {
        self.running.as_ref().map(|r| r.label.clone())
    }

    fn spawn(&mut self, ctx: &Context, label: &str, args: &[String], then_index: bool) -> Result<()> {
        anyhow::ensure!(self.running.is_none(), "c'è già un lavoro in corso");
        let logs = ctx.data.join("logs");
        std::fs::create_dir_all(&logs)?;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let log = logs.join(format!("{}-{stamp}.log", label.split_whitespace().next().unwrap_or("lavoro")));
        let out = std::fs::File::create(&log)?;
        let exe = std::env::current_exe().context("eseguibile non trovato")?;
        let mut cmd = Command::new(exe);
        if let Some(c) = &ctx.config {
            cmd.arg("--config").arg(c);
        }
        cmd.arg("--data").arg(&ctx.data).args(args);
        let child = cmd.stdin(Stdio::null()).stdout(out.try_clone()?).stderr(out).spawn()?;
        self.running = Some(Running { label: label.into(), child, started: now(), log, then_index });
        Ok(())
    }

    /// Controlla se il lavoro è finito; dopo un crawl riuscito avvia l'indice se richiesto.
    pub fn poll(&mut self, ctx: &Context) {
        let Some(r) = self.running.as_mut() else { return };
        let Ok(Some(status)) = r.child.try_wait() else { return };
        let r = self.running.take().unwrap();
        let ok = status.success();
        self.history.insert(0, Finished { label: r.label, started: r.started, ended: now(), ok, log: r.log });
        self.history.truncate(12);
        if ok && r.then_index {
            if let Err(e) = self.spawn(ctx, "indice", &["index".into()], false) {
                tracing::warn!("indicizzazione dopo il crawl non avviata: {e}");
            }
        }
    }

    /// Ferma il lavoro come Ctrl-C: il crawl salva lo stato e si chiude in ordine.
    fn stop(&mut self) -> Result<()> {
        let r = self.running.as_mut().context("nessun lavoro in corso")?;
        r.then_index = false;
        let ok = Command::new("kill").arg("-INT").arg(r.child.id().to_string()).status()?.success();
        anyhow::ensure!(ok, "segnale di arresto non inviato");
        Ok(())
    }
}

/// "12.345 domini, aggiornata il …" oppure "Lista non ancora scaricata".
fn safesearch_status(data: &std::path::Path) -> String {
    let path = data.join(crate::index::safesearch::LIST);
    let Ok(meta) = std::fs::metadata(&path) else { return "Lista non ancora scaricata".into() };
    let lines = std::fs::read_to_string(&path).map(|t| t.lines().count()).unwrap_or(0);
    let when = meta.modified().ok().and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok()).map(|d| d.as_secs() as i64).unwrap_or(0);
    format!("{} domini, aggiornata il {}", crate::web::fmt_int(lines as u64), fmt_time(when))
}

/// Ultime righe di un registro.
fn tail(path: &PathBuf, lines: usize) -> String {
    let text = std::fs::read(path).map(|b| String::from_utf8_lossy(&b[b.len().saturating_sub(64 * 1024)..]).into_owned());
    let text = text.unwrap_or_default();
    let v: Vec<&str> = text.lines().collect();
    v[v.len().saturating_sub(lines)..].join("\n")
}

#[derive(Deserialize, Default)]
pub struct PageParams {
    ok: Option<String>,
    err: Option<String>,
}

pub async fn page(State(state): State<Arc<AdminState>>, Query(p): Query<PageParams>) -> Html<String> {
    let mut jobs = state.jobs.lock().unwrap();
    jobs.poll(&state.ctx);
    let mut h = format!("<h1>Crawl e indice</h1>{}", flash(p.ok.as_deref(), p.err.as_deref()));
    let refresh = jobs.running.is_some().then_some(3);
    if let Some(r) = &jobs.running {
        h.push_str(&format!(
            r#"<section class="card wide"><h2>In corso: {}</h2><p class="sub">Avviato {} · da {} · processo {}{}</p>
<form method="post" action="/lavori/ferma">{}<button class="btn danger" type="submit">Ferma</button></form>
<pre class="log">{}</pre></section>"#,
            esc(&r.label),
            fmt_time(r.started),
            fmt_duration(now() - r.started),
            r.child.id(),
            if r.then_index { " · poi ricostruisce l'indice" } else { "" },
            token_field(&state),
            esc(&tail(&r.log, 40))
        ));
    } else {
        h.push_str(&format!(
            r#"<div class="cards"><section class="card"><h2>Avvia un crawl</h2>
<form class="stack-form" method="post" action="/lavori/avvia">{tok}<input type="hidden" name="kind" value="crawl">
<label for="max_pages">Pagine da archiviare in tutto (vuoto = come in configurazione)</label><input id="max_pages" name="max_pages" type="number" min="1" max="100000000" placeholder="10000">
<label for="favor">Lingue da favorire (vuoto = come in configurazione)</label><input id="favor" name="favor" type="text" placeholder="it, fr">
<label class="check"><input type="checkbox" name="then_index" value="1" checked> Poi ricostruisci l'indice</label>
<button class="btn primary" type="submit">Avvia il crawl</button></form>
<p class="sub">Il crawl riprende da dove era rimasto. Le segnalazioni approvate vengono visitate per prime.</p></section>
<section class="card"><h2>Ricostruisci l'indice</h2><p class="sub">Rilegge l'archivio e ricostruisce l'indice da zero. Il server pubblico carica il nuovo indice da solo, entro 5 secondi dalla fine.</p>
<form method="post" action="/lavori/avvia">{tok}<input type="hidden" name="kind" value="index"><button class="btn primary" type="submit">Ricostruisci l'indice</button></form></section>
<section class="card"><h2>Lista SafeSearch</h2><p class="sub">{safe}. Scarica la lista UT1 dei siti per adulti (Università di Tolosa); vale dalla prossima ricostruzione dell'indice.</p>
<form method="post" action="/lavori/avvia">{tok}<input type="hidden" name="kind" value="liste"><button class="btn" type="submit">Aggiorna la lista</button></form></section></div>"#,
            tok = token_field(&state),
            safe = safesearch_status(&state.ctx.data)
        ));
    }
    if !jobs.history.is_empty() {
        let mut rows = String::new();
        for f in &jobs.history {
            rows.push_str(&format!(
                r#"<tr><td>{}</td><td>{}</td><td>{}</td><td><span class="st st-{}">{}</span></td></tr>"#,
                esc(&f.label),
                fmt_time(f.started),
                fmt_duration(f.ended - f.started),
                if f.ok { "finito" } else { "errore" },
                if f.ok { "riuscito" } else { "non riuscito" }
            ));
        }
        let last = &jobs.history[0];
        h.push_str(&format!(
            r#"<section class="card wide"><h2>Lavori di questa sessione</h2><div class="scroll"><table class="grid"><thead><tr><th>Lavoro</th><th>Avvio</th><th>Durata</th><th>Esito</th></tr></thead><tbody>{rows}</tbody></table></div>
<h3>Ultime righe del registro: {}</h3><pre class="log">{}</pre></section>"#,
            esc(&last.label),
            esc(&tail(&last.log, 25))
        ));
    }
    shell("Crawl e indice", "/lavori", &h, refresh)
}

#[derive(Deserialize)]
pub struct StartForm {
    t: String,
    kind: String,
    max_pages: Option<String>,
    favor: Option<String>,
    then_index: Option<String>,
}

pub async fn start(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<StartForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let mut jobs = state.jobs.lock().unwrap();
    jobs.poll(&state.ctx);
    let res = match f.kind.as_str() {
        "index" => jobs.spawn(&state.ctx, "indice", &["index".into()], false),
        "liste" => jobs.spawn(&state.ctx, "lista SafeSearch", &["liste".into()], false),
        "aggiorna" => {
            let label = if f.then_index.is_some() { "aggiornamento e indice" } else { "aggiornamento" };
            jobs.spawn(&state.ctx, label, &["aggiorna".into()], f.then_index.is_some())
        }
        "crawl" => {
            let mut args = vec!["crawl".to_string()];
            if let Some(n) = f.max_pages.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
                match n.parse::<usize>() {
                    Ok(n) if n > 0 => args.extend(["--max-pages".into(), n.to_string()]),
                    _ => return Redirect::to("/lavori?err=Numero+di+pagine+non+valido").into_response(),
                }
            }
            let favor: Vec<String> = f.favor.unwrap_or_default().split([',', ' ']).map(|s| s.trim().to_lowercase())
                .filter(|s| s.len() >= 2 && s.len() <= 3 && s.chars().all(|c| c.is_ascii_lowercase())).collect();
            if !favor.is_empty() {
                args.extend(["--favor-langs".into(), favor.join(",")]);
            }
            let label = if f.then_index.is_some() { "crawl e indice" } else { "crawl" };
            jobs.spawn(&state.ctx, label, &args, f.then_index.is_some())
        }
        _ => Err(anyhow::anyhow!("lavoro sconosciuto")),
    };
    match res {
        Ok(()) => Redirect::to("/lavori").into_response(),
        Err(e) => Redirect::to(&format!("/lavori?err={}", url::form_urlencoded::byte_serialize(e.to_string().as_bytes()).collect::<String>())).into_response(),
    }
}

#[derive(Deserialize)]
pub struct StopForm {
    t: String,
}

pub async fn stop(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<StopForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    match state.jobs.lock().unwrap().stop() {
        Ok(()) => Redirect::to("/lavori?ok=Arresto+richiesto:+il+lavoro+salva+lo+stato+e+si+chiude").into_response(),
        Err(e) => Redirect::to(&format!("/lavori?err={}", url::form_urlencoded::byte_serialize(e.to_string().as_bytes()).collect::<String>())).into_response(),
    }
}
