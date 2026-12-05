//! Lavori lanciati dall'amministrazione, come processi separati dello stesso
//! eseguibile, con il registro in data/logs/. Due corsie: quella principale
//! (crawl, aggiornamento, import, indice, liste: uno alla volta) e quella in
//! background per i vettori semantici, che durano ore e non devono bloccare
//! il resto.

mod page;

pub use page::page;

use super::layout::check_post;
use super::{AdminState, Context};
use anyhow::{Context as _, Result};
use axum::extract::{Form, State};
use axum::http::HeaderMap;
use axum::response::{IntoResponse, Redirect, Response};
use serde::Deserialize;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Arc;

#[derive(Clone, Copy, PartialEq)]
pub enum Lane {
    Main,
    Background,
}

/// Cosa fare dopo un lavoro riuscito.
#[derive(Clone, Copy, PartialEq)]
enum Then {
    Nothing,
    Index,
    Vectors,
}

struct Running {
    label: String,
    child: Child,
    started: i64,
    log: PathBuf,
    then: Then,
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
    main: Option<Running>,
    background: Option<Running>,
    history: Vec<Finished>,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// I vettori si calcolano dopo l'indice se la semantica è accesa e il modello c'è.
fn vectors_wanted(ctx: &Context) -> bool {
    crate::config::current().semantic.enabled && crate::semantic::download::is_present(&ctx.data)
}

impl Jobs {
    pub fn running_label(&self) -> Option<String> {
        self.main.as_ref().or(self.background.as_ref()).map(|r| r.label.clone())
    }

    fn slot(&mut self, lane: Lane) -> &mut Option<Running> {
        match lane {
            Lane::Main => &mut self.main,
            Lane::Background => &mut self.background,
        }
    }

    fn spawn(&mut self, ctx: &Context, lane: Lane, label: &str, args: &[String], then: Then) -> Result<()> {
        anyhow::ensure!(self.slot(lane).is_none(), "c'è già un lavoro in corso in questa corsia");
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
        *self.slot(lane) = Some(Running { label: label.into(), child, started: now(), log, then });
        Ok(())
    }

    /// Controlla se i lavori sono finiti e avvia quelli in catena (indice, vettori).
    pub fn poll(&mut self, ctx: &Context) {
        for lane in [Lane::Main, Lane::Background] {
            let Some(r) = self.slot(lane).as_mut() else { continue };
            let Ok(Some(status)) = r.child.try_wait() else { continue };
            let r = self.slot(lane).take().unwrap();
            let ok = status.success();
            self.history.insert(0, Finished { label: r.label, started: r.started, ended: now(), ok, log: r.log });
            self.history.truncate(12);
            if !ok {
                continue;
            }
            let next = match r.then {
                Then::Index => self.spawn(ctx, Lane::Main, "indice", &["index".into()], Then::Vectors),
                Then::Vectors if vectors_wanted(ctx) && self.background.is_none() => {
                    self.spawn(ctx, Lane::Background, "vettori semantici", &["vettori".into()], Then::Nothing)
                }
                _ => Ok(()),
            };
            if let Err(e) = next {
                tracing::warn!("lavoro in catena non avviato: {e}");
            }
        }
    }

    /// Ferma il lavoro come Ctrl-C: il crawl salva lo stato e si chiude in ordine.
    fn stop(&mut self, lane: Lane) -> Result<()> {
        let r = self.slot(lane).as_mut().context("nessun lavoro in corso")?;
        r.then = Then::Nothing;
        let ok = Command::new("kill").arg("-INT").arg(r.child.id().to_string()).status()?.success();
        anyhow::ensure!(ok, "segnale di arresto non inviato");
        Ok(())
    }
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
    let then = if f.then_index.is_some() { Then::Index } else { Then::Nothing };
    let ctx = &state.ctx;
    let res = match f.kind.as_str() {
        "index" => jobs.spawn(ctx, Lane::Main, "indice", &["index".into()], Then::Vectors),
        "vettori" => jobs.spawn(ctx, Lane::Background, "vettori semantici", &["vettori".into()], Then::Nothing),
        "liste" => jobs.spawn(ctx, Lane::Main, "lista SafeSearch", &["liste".into()], Then::Nothing),
        "importa" => {
            let label = if then == Then::Index { "import Common Crawl e indice" } else { "import Common Crawl" };
            jobs.spawn(ctx, Lane::Main, label, &["importa".into(), "tutti".into()], then)
        }
        "aggiorna" => {
            let label = if then == Then::Index { "aggiornamento e indice" } else { "aggiornamento" };
            jobs.spawn(ctx, Lane::Main, label, &["aggiorna".into()], then)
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
            let label = if then == Then::Index { "crawl e indice" } else { "crawl" };
            jobs.spawn(ctx, Lane::Main, label, &args, then)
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
    lane: Option<String>,
}

pub async fn stop(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<StopForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let lane = if f.lane.as_deref() == Some("bg") { Lane::Background } else { Lane::Main };
    match state.jobs.lock().unwrap().stop(lane) {
        Ok(()) => Redirect::to("/lavori?ok=Arresto+richiesto:+il+lavoro+salva+lo+stato+e+si+chiude").into_response(),
        Err(e) => Redirect::to(&format!("/lavori?err={}", url::form_urlencoded::byte_serialize(e.to_string().as_bytes()).collect::<String>())).into_response(),
    }
}
