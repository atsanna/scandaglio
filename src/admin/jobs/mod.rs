// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Jobs launched by the administration, as separate processes of the same
//! executable, with their log in data/logs/. Two lanes: the main one
//! (crawl, update, import, index, lists: one at a time) and the background
//! one for the semantic and image vectors (which last hours and must not
//! block the rest), the quality scores, the maps and the ranking
//! evaluation.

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

/// What to do after a successful job.
#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Then {
    Nothing,
    Index,
    /// Index update with only the new pages (index --new).
    IndexAdd,
    Vectors,
}

/// `label` is the catalog key of the job's name (admin.job.<label>).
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

/// A chained job waiting for its lane (and, with admin.one_job_at_a_time, for the other one).
struct Pending {
    lane: Lane,
    label: &'static str,
    args: Vec<String>,
    then: Then,
}

#[derive(Default)]
pub struct Jobs {
    main: Option<Running>,
    background: Option<Running>,
    history: Vec<Finished>,
    /// Suggestion approved while another job was running: crawl as soon as possible.
    pending_suggest: bool,
    /// Chained jobs (index after a crawl, vectors after the index) not started yet.
    pending: Vec<Pending>,
}

/// admin.one_job_at_a_time: background jobs and crawl/index/refresh never run together.
fn one_at_a_time() -> bool {
    crate::config::current().admin.one_job_at_a_time
}

/// What happened after a suggestion was approved (key in admin.msg).
pub fn approved_message(outcome: SuggestOutcome) -> &'static str {
    match outcome {
        SuggestOutcome::Started => "sugg_crawl_started",
        SuggestOutcome::Running => "sugg_crawl_running",
        SuggestOutcome::Queued => "sugg_crawl_queued",
        SuggestOutcome::Manual => "done",
    }
}

pub enum SuggestOutcome {
    /// A crawl was started now.
    Started,
    /// A crawl is already running: it picks it up within a minute.
    Running,
    /// Another job is running: the crawl starts as soon as it ends.
    Queued,
    /// Automatic start turned off (admin.auto_crawl_suggestions).
    Manual,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// Start of the log file name (data/logs/<start>-<date>.log).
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

/// The vectors are computed after the index if semantic search is on and the model is present.
fn vectors_wanted(ctx: &Context) -> bool {
    crate::config::current().semantic.enabled && crate::semantic::download::is_present(&ctx.data)
}

impl Jobs {
    /// Key of the running job's name (admin.job.<key>).
    pub fn running_label(&self) -> Option<&'static str> {
        self.main.as_ref().or(self.background.as_ref()).map(|r| r.label)
    }

    /// Key of the job running on the lane, if any.
    pub fn label(&self, lane: Lane) -> Option<&'static str> {
        match lane {
            Lane::Main => self.main.as_ref(),
            Lane::Background => self.background.as_ref(),
        }
        .map(|r| r.label)
    }

    /// Is a job running on the lane?
    pub(crate) fn busy(&mut self, lane: Lane) -> bool {
        self.slot(lane).is_some() || (one_at_a_time() && (self.main.is_some() || self.background.is_some()))
    }

    fn slot(&mut self, lane: Lane) -> &mut Option<Running> {
        match lane {
            Lane::Main => &mut self.main,
            Lane::Background => &mut self.background,
        }
    }

    pub(crate) fn spawn(&mut self, ctx: &Context, lane: Lane, label: &'static str, args: &[String], then: Then) -> Result<()> {
        anyhow::ensure!(self.slot(lane).is_none(), "a job is already running in this lane");
        anyhow::ensure!(!(one_at_a_time() && (self.main.is_some() || self.background.is_some())), "a job is already running (admin.one_job_at_a_time)");
        let logs = ctx.data.join("logs");
        std::fs::create_dir_all(&logs)?;
        let stamp = chrono::Local::now().format("%Y%m%d-%H%M%S");
        let log = logs.join(format!("{}-{stamp}.log", log_stem(label)));
        let out = std::fs::File::create(&log)?;
        // If the executable was replaced while the administration is running (dist.sh),
        // Linux appends " (deleted)" to the path: use the new one at the same place.
        let exe = std::env::current_exe().context("executable not found")?;
        let exe = std::path::PathBuf::from(exe.to_string_lossy().trim_end_matches(" (deleted)").to_string());
        // Vectors (of pages and images) on the graphics card run with the CUDA build, if present and allowed by the configuration.
        let exe = match crate::gpu::cuda_exe() {
            Some(cuda) if (label == "vectors" || label == "images") && matches!(crate::gpu::plan(&crate::gpu::detect(), true), crate::gpu::Plan::Gpu { .. }) => cuda,
            _ => exe,
        };
        let mut cmd = Command::new(exe);
        if let Some(c) = &ctx.config {
            cmd.arg("--config").arg(c);
        }
        cmd.arg("--data").arg(&ctx.data).args(args);
        // Own process group: restarting the administration does not interrupt the job.
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            cmd.process_group(0);
        }
        let child = cmd.stdin(Stdio::null()).stdout(out.try_clone()?).stderr(out).spawn()?;
        *self.slot(lane) = Some(Running { label, child, started: now(), log, then });
        Ok(())
    }

    /// Checks whether the jobs have finished and starts the chained ones (index, vectors).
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
                Then::Index => Some(Pending { lane: Lane::Main, label: "index", args: vec!["index".into()], then: Then::Vectors }),
                Then::IndexAdd => Some(Pending { lane: Lane::Main, label: "index_add", args: vec!["index".into(), "--new".into()], then: Then::Vectors }),
                Then::Vectors if vectors_wanted(ctx) => Some(Pending { lane: Lane::Background, label: "vectors", args: vec!["vectors".into()], then: Then::Nothing }),
                _ => None,
            };
            // Chained jobs start at once, or as soon as the lanes allow it.
            if let Some(p) = next {
                if !self.pending.iter().any(|q| q.label == p.label) {
                    self.pending.push(p);
                }
            }
        }
        let mut i = 0;
        while i < self.pending.len() {
            let lane = self.pending[i].lane;
            // Vectors already running in the background: a second computation is not needed.
            if self.pending[i].label == "vectors" && self.label(Lane::Background) == Some("vectors") {
                self.pending.remove(i);
                continue;
            }
            if self.busy(lane) {
                i += 1;
                continue;
            }
            let p = self.pending.remove(i);
            if let Err(e) = self.spawn(ctx, p.lane, p.label, &p.args, p.then) {
                tracing::warn!("chained job not started: {e}");
            }
        }
        if self.pending_suggest && self.pending.is_empty() && !self.busy(Lane::Main) {
            self.pending_suggest = false;
            if let Err(e) = self.start_suggest_crawl(ctx) {
                tracing::warn!("suggestions crawl not started: {e}");
            }
        }
    }

    fn start_suggest_crawl(&mut self, ctx: &Context) -> Result<()> {
        self.spawn(ctx, Lane::Main, "crawl_suggest", &["crawl".into()], Then::IndexAdd)
    }

    /// At administration startup: if there are approved suggestions not yet
    /// indexed, a crawl starts as soon as the main lane is free (only once).
    pub fn resume_suggestions(&mut self, ctx: &Context) {
        if !crate::config::current().admin.auto_crawl_suggestions {
            return;
        }
        // Only suggestions never tried: those already discarded with a reason
        // (noindex, site not responding…) do not relaunch a crawl at every startup.
        let approved = crate::settings::Settings::open_existing(&ctx.data).ok().flatten().and_then(|s| s.approved_urls().ok()).unwrap_or_default();
        let conn = super::data::open_ro(&ctx.data.join("crawl.db")).ok().flatten();
        let waiting = approved.iter().any(|u| match conn.as_ref().and_then(|c| super::data::crawl_state(c, u)) {
            None => true,
            Some((status, reason)) => status == crate::store::ST_QUEUED && reason.is_none(),
        });
        if let Some(pid) = crate::lock::Lock::holder(&ctx.data, crate::lock::WRITER) {
            tracing::info!("approved suggestions waiting, but a job is already running (process {pid}): it will pick them up");
            return;
        }
        if waiting {
            tracing::info!("approved suggestions waiting: crawl as soon as possible");
            self.pending_suggest = true;
        }
    }

    /// A suggestion was approved: a crawl takes it on at once, within a minute
    /// if one is already running, or as soon as the running job ends.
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
                    tracing::warn!("suggestions crawl not started: {e}");
                    SuggestOutcome::Manual
                }
            },
        }
    }

    /// Stops the job like Ctrl-C: the crawl saves its state and shuts down cleanly.
    fn stop(&mut self, lane: Lane) -> Result<()> {
        let r = self.slot(lane).as_mut().context("no job running")?;
        r.then = Then::Nothing;
        // To the job's whole group (process_group(0)): also to the programs it
        // started, such as GDAL for satellite imagery. Sent directly, without the
        // external `kill` program, which minimal container images do not have.
        interrupt_group(r.child.id())
    }
}

/// Sends SIGINT (like Ctrl-C) to the process group led by `pid`.
fn interrupt_group(pid: u32) -> Result<()> {
    let pid = rustix::process::Pid::from_raw(pid as i32).context("invalid process id")?;
    rustix::process::kill_process_group(pid, rustix::process::Signal::Int).context("stop signal not sent")?;
    Ok(())
}

#[cfg(test)]
mod stop_tests {
    use std::os::unix::process::{CommandExt, ExitStatusExt};

    #[test]
    fn interrupt_stops_the_whole_group() {
        // A shell running a child in the foreground: both must end, without the external `kill`.
        let mut child = std::process::Command::new("sh").args(["-c", "sleep 30; true"]).process_group(0).spawn().unwrap();
        std::thread::sleep(std::time::Duration::from_millis(200));
        super::interrupt_group(child.id()).unwrap();
        let status = child.wait().unwrap();
        assert!(status.signal() == Some(2) || !status.success(), "{status:?}");
        // The child (sleep) ended too: the group is empty and a second signal fails.
        std::thread::sleep(std::time::Duration::from_millis(200));
        assert!(super::interrupt_group(child.id()).is_err());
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

/// Crawl arguments from the form; None if the number of pages is invalid.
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
        "vettori" => (Lane::Background, "vectors", vec!["vectors".into()], Then::Nothing),
        "immagini" => (Lane::Background, "images", vec!["images".into()], Then::Nothing),
        "qualita" => (Lane::Background, "quality", vec!["quality".into()], Then::Nothing),
        "liste" => (Lane::Main, "lists", vec!["lists".into()], Then::Nothing),
        "mappe" => (Lane::Background, "maps", vec!["maps".into()], Then::Nothing),
        "importa" => (Lane::Main, chain("import", "import_index"), vec!["import".into(), "all".into()], then),
        "aggiorna" => (Lane::Main, chain("refresh", "refresh_index"), vec!["refresh".into()], then),
        "crawl" => match crawl_args(&f) {
            Some(args) => (Lane::Main, chain("crawl", "crawl_index"), args, then),
            None => return redirect("/jobs", "err", "job_bad_pages"),
        },
        _ => return redirect("/jobs", "err", "job_unknown"),
    };
    if jobs.slot(lane).is_some() {
        return redirect("/jobs", "err", "job_busy");
    }
    match jobs.spawn(&state.ctx, lane, label, &args, next) {
        Ok(()) => Redirect::to("/jobs").into_response(),
        Err(e) => redirect("/jobs", "err", &e.to_string()),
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
        return redirect("/jobs", "err", "job_none");
    }
    match jobs.stop(lane) {
        Ok(()) => redirect("/jobs", "ok", "job_stop_requested"),
        Err(e) => redirect("/jobs", "err", &e.to_string()),
    }
}
