// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Lavori lanciati dall'amministrazione, come processi separati dello stesso
//! eseguibile, con il registro in data/logs/. Due corsie: quella principale
//! (crawl, aggiornamento, import, indice, liste: uno alla volta) e quella in
//! background per i vettori semantici e delle immagini (che durano ore e non
//! devono bloccare il resto), i punteggi di qualità, le mappe e la valutazione
//! dell'ordinamento.

mod page;

pub use page::page;

use super::layout::check_post;
use super::ui::redirect;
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
pub(crate) enum Then {
    Nothing,
    Index,
    /// Aggiornamento dell'indice con le sole pagine nuove (index --nuove).
    IndexAdd,
    Vectors,
}

/// `label` è la chiave del nome del lavoro nel catalogo (admin.job.<label>).
struct Running {
    label: &'static str,
    child: Child,
    started: i64,
    log: PathBuf,
    then: Then,
}

pub struct Finished {
    label: &'static str,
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
    /// Segnalazione approvata mentre girava un altro lavoro: crawl appena possibile.
    pending_suggest: bool,
}

/// Che cosa è successo dopo l'approvazione di una segnalazione (chiave di admin.msg).
pub fn approved_message(outcome: SuggestOutcome) -> &'static str {
    match outcome {
        SuggestOutcome::Started => "sugg_crawl_started",
        SuggestOutcome::Running => "sugg_crawl_running",
        SuggestOutcome::Queued => "sugg_crawl_queued",
        SuggestOutcome::Manual => "done",
    }
}

pub enum SuggestOutcome {
    /// Avviato ora un crawl.
    Started,
    /// Un crawl è già in corso: la prende entro un minuto.
    Running,
    /// Gira un altro lavoro: il crawl parte appena finisce.
    Queued,
    /// Avvio automatico spento (admin.auto_crawl_suggestions).
    Manual,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Inizio del nome del file di registro (data/logs/<inizio>-<data>.log).
fn log_stem(label: &str) -> &'static str {
    match label {
        "crawl" | "crawl_index" | "crawl_suggest" => "crawl",
        "index" | "index_add" => "indice",
        "vectors" => "vettori",
        "images" => "immagini",
        "quality" => "qualita",
        "lists" => "lista",
        "maps" => "mappe",
        "kiwix" => "kiwix",
        "backup" => "backup",
        "restore" | "restore_index" => "ripristino",
        "import" | "import_index" => "import",
        "refresh" | "refresh_index" => "aggiornamento",
        "eval" => "valutazione",
        _ => "lavoro",
    }
}

/// I vettori si calcolano dopo l'indice se la semantica è accesa e il modello c'è.
fn vectors_wanted(ctx: &Context) -> bool {
    crate::config::current().semantic.enabled && crate::semantic::download::is_present(&ctx.data)
}

impl Jobs {
    /// Chiave del nome del lavoro in corso (admin.job.<chiave>).
    pub fn running_label(&self) -> Option<&'static str> {
        self.main.as_ref().or(self.background.as_ref()).map(|r| r.label)
    }

    /// Chiave del lavoro in corso sulla corsia, se ce n'è uno.
    pub fn label(&self, lane: Lane) -> Option<&'static str> {
        match lane {
            Lane::Main => self.main.as_ref(),
            Lane::Background => self.background.as_ref(),
        }
        .map(|r| r.label)
    }

    /// C'è un lavoro in corso sulla corsia?
    pub(crate) fn busy(&mut self, lane: Lane) -> bool {
        self.slot(lane).is_some()
    }

    fn slot(&mut self, lane: Lane) -> &mut Option<Running> {
        match lane {
            Lane::Main => &mut self.main,
            Lane::Background => &mut self.background,
        }
    }

    pub(crate) fn spawn(&mut self, ctx: &Context, lane: Lane, label: &'static str, args: &[String], then: Then) -> Result<()> {
        anyhow::ensure!(self.slot(lane).is_none(), "c'è già un lavoro in corso in questa corsia");
        let logs = ctx.data.join("logs");
        std::fs::create_dir_all(&logs)?;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let log = logs.join(format!("{}-{stamp}.log", log_stem(label)));
        let out = std::fs::File::create(&log)?;
        // Se l'eseguibile è stato sostituito mentre l'amministrazione gira (dist.sh),
        // Linux aggiunge " (deleted)" al percorso: si usa quello nuovo allo stesso posto.
        let exe = std::env::current_exe().context("eseguibile non trovato")?;
        let exe = std::path::PathBuf::from(exe.to_string_lossy().trim_end_matches(" (deleted)").to_string());
        // I vettori (delle pagine e delle immagini) sulla scheda grafica girano con la variante CUDA, se c'è e la configurazione lo consente.
        let exe = match crate::gpu::cuda_exe() {
            Some(cuda) if (label == "vectors" || label == "images") && matches!(crate::gpu::plan(&crate::gpu::detect(), true), crate::gpu::Plan::Gpu { .. }) => cuda,
            _ => exe,
        };
        let mut cmd = Command::new(exe);
        if let Some(c) = &ctx.config {
            cmd.arg("--config").arg(c);
        }
        cmd.arg("--data").arg(&ctx.data).args(args);
        // Gruppo di processi proprio: un riavvio dell'amministrazione non interrompe il lavoro.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let child = cmd.stdin(Stdio::null()).stdout(out.try_clone()?).stderr(out).spawn()?;
        *self.slot(lane) = Some(Running { label, child, started: now(), log, then });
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
                Then::Index => self.spawn(ctx, Lane::Main, "index", &["index".into()], Then::Vectors),
                Then::IndexAdd => self.spawn(ctx, Lane::Main, "index_add", &["index".into(), "--nuove".into()], Then::Vectors),
                Then::Vectors if vectors_wanted(ctx) && self.background.is_none() => {
                    self.spawn(ctx, Lane::Background, "vectors", &["vettori".into()], Then::Nothing)
                }
                _ => Ok(()),
            };
            if let Err(e) = next {
                tracing::warn!("lavoro in catena non avviato: {e}");
            }
        }
        if self.pending_suggest && self.main.is_none() {
            self.pending_suggest = false;
            if let Err(e) = self.start_suggest_crawl(ctx) {
                tracing::warn!("crawl delle segnalazioni non avviato: {e}");
            }
        }
    }

    fn start_suggest_crawl(&mut self, ctx: &Context) -> Result<()> {
        self.spawn(ctx, Lane::Main, "crawl_suggest", &["crawl".into()], Then::IndexAdd)
    }

    /// All'avvio dell'amministrazione: se ci sono segnalazioni approvate non ancora
    /// indicizzate, un crawl parte appena la corsia principale è libera (una volta sola).
    pub fn resume_suggestions(&mut self, ctx: &Context) {
        if !crate::config::current().admin.auto_crawl_suggestions {
            return;
        }
        // Solo le segnalazioni mai provate: quelle già scartate con un motivo
        // (noindex, sito che non risponde…) non rilanciano un crawl a ogni avvio.
        let approved = crate::settings::Settings::open_existing(&ctx.data).ok().flatten().and_then(|s| s.approved_urls().ok()).unwrap_or_default();
        let conn = super::data::open_ro(&ctx.data.join("crawl.db")).ok().flatten();
        let waiting = approved.iter().any(|u| match conn.as_ref().and_then(|c| super::data::crawl_state(c, u)) {
            None => true,
            Some((status, reason)) => status == crate::store::ST_QUEUED && reason.is_none(),
        });
        if let Some(pid) = crate::lock::Lock::holder(&ctx.data, crate::lock::WRITER) {
            tracing::info!("segnalazioni approvate in attesa, ma c'è già un lavoro in corso (processo {pid}): le prenderà quello");
            return;
        }
        if waiting {
            tracing::info!("segnalazioni approvate in attesa: crawl appena possibile");
            self.pending_suggest = true;
        }
    }

    /// Una segnalazione è stata approvata: un crawl la prende in carico subito,
    /// entro un minuto se ne gira già uno, o appena finisce il lavoro in corso.
    pub fn suggestion_approved(&mut self, ctx: &Context) -> SuggestOutcome {
        if !crate::config::current().admin.auto_crawl_suggestions {
            return SuggestOutcome::Manual;
        }
        self.poll(ctx);
        match &self.main {
            Some(r) if r.label.starts_with("crawl") => SuggestOutcome::Running,
            Some(_) => {
                self.pending_suggest = true;
                SuggestOutcome::Queued
            }
            None if crate::lock::Lock::holder(&ctx.data, crate::lock::WRITER).is_some() => SuggestOutcome::Running,
            None => match self.start_suggest_crawl(ctx) {
                Ok(()) => SuggestOutcome::Started,
                Err(e) => {
                    tracing::warn!("crawl delle segnalazioni non avviato: {e}");
                    SuggestOutcome::Manual
                }
            },
        }
    }

    /// Ferma il lavoro come Ctrl-C: il crawl salva lo stato e si chiude in ordine.
    fn stop(&mut self, lane: Lane) -> Result<()> {
        let r = self.slot(lane).as_mut().context("nessun lavoro in corso")?;
        r.then = Then::Nothing;
        // A tutto il gruppo del lavoro (process_group(0)): anche ai programmi che ha
        // avviato, come GDAL per le immagini satellitari.
        let ok = Command::new("kill").arg("-INT").arg("--").arg(format!("-{}", r.child.id())).status()?.success();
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

/// Argomenti del crawl dal modulo; None se il numero di pagine non è valido.
fn crawl_args(f: &StartForm) -> Option<Vec<String>> {
    let mut args = vec!["crawl".to_string()];
    if let Some(n) = f.max_pages.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        match n.parse::<usize>() {
            Ok(n) if n > 0 => args.extend(["--max-pages".into(), n.to_string()]),
            _ => return None,
        }
    }
    let favor: Vec<String> = f.favor.clone().unwrap_or_default().split([',', ' ']).map(|s| s.trim().to_lowercase())
        .filter(|s| s.len() >= 2 && s.len() <= 3 && s.chars().all(|c| c.is_ascii_lowercase())).collect();
    if !favor.is_empty() {
        args.extend(["--favor-langs".into(), favor.join(",")]);
    }
    Some(args)
}

pub async fn start(State(state): State<Arc<AdminState>>, headers: HeaderMap, Form(f): Form<StartForm>) -> Response {
    if let Err(r) = check_post(&state, &headers, &f.t) {
        return r;
    }
    let mut jobs = state.jobs.lock().unwrap();
    jobs.poll(&state.ctx);
    let then = if f.then_index.is_some() { Then::Index } else { Then::Nothing };
    let chain = |plain: &'static str, with_index: &'static str| if then == Then::Index { with_index } else { plain };
    let (lane, label, args, next) = match f.kind.as_str() {
        "index" => (Lane::Main, "index", vec!["index".into()], Then::Vectors),
        "vettori" => (Lane::Background, "vectors", vec!["vettori".into()], Then::Nothing),
        "immagini" => (Lane::Background, "images", vec!["immagini".into()], Then::Nothing),
        "qualita" => (Lane::Background, "quality", vec!["qualita".into()], Then::Nothing),
        "liste" => (Lane::Main, "lists", vec!["liste".into()], Then::Nothing),
        "mappe" => (Lane::Background, "maps", vec!["mappe".into()], Then::Nothing),
        "importa" => (Lane::Main, chain("import", "import_index"), vec!["importa".into(), "tutti".into()], then),
        "aggiorna" => (Lane::Main, chain("refresh", "refresh_index"), vec!["aggiorna".into()], then),
        "crawl" => match crawl_args(&f) {
            Some(args) => (Lane::Main, chain("crawl", "crawl_index"), args, then),
            None => return redirect("/lavori", "err", "job_bad_pages"),
        },
        _ => return redirect("/lavori", "err", "job_unknown"),
    };
    if jobs.slot(lane).is_some() {
        return redirect("/lavori", "err", "job_busy");
    }
    match jobs.spawn(&state.ctx, lane, label, &args, next) {
        Ok(()) => Redirect::to("/lavori").into_response(),
        Err(e) => redirect("/lavori", "err", &e.to_string()),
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
    let mut jobs = state.jobs.lock().unwrap();
    if jobs.slot(lane).is_none() {
        return redirect("/lavori", "err", "job_none");
    }
    match jobs.stop(lane) {
        Ok(()) => redirect("/lavori", "ok", "job_stop_requested"),
        Err(e) => redirect("/lavori", "err", &e.to_string()),
    }
}
