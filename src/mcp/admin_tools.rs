// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! MCP configuration tools (only with mcp.allow_admin): site weights,
//! suggestions, scandaglio.toml options (with the same checks as the
//! Configuration page, keys masked) and starting jobs.

use super::Ctx;
use crate::config::form::{self, Kind};
use crate::settings::{self, Settings};
use anyhow::{anyhow, bail, Context, Result};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::process::{Command, Stdio};

fn tool(name: &str, description: &str, props: Value, required: &[&str]) -> Value {
    json!({ "name": name, "description": description, "inputSchema": { "type": "object", "properties": props, "required": required } })
}

pub fn list() -> Vec<Value> {
    vec![
        tool("list_weights", "Site weights: >1 promotes among the top results, <1 demotes, 0 excludes.", json!({}), &[]),
        tool(
            "set_weight",
            "Sets the weight of a site and its subdomains (1 = normal, 0 = excluded). Takes effect immediately on the public server.",
            json!({ "site": { "type": "string" }, "weight": { "type": "number", "minimum": 0, "maximum": 10 }, "note": { "type": "string" } }),
            &["site", "weight"],
        ),
        tool("delete_weight", "Removes the weight of a site (back to normal).", json!({ "site": { "type": "string" } }), &["site"]),
        tool("list_suggestions", "Sites suggested for indexing and their status.", json!({}), &[]),
        tool(
            "add_suggestion",
            "Suggests a site or page to index (already approved): it joins the next crawl, or the running one within a minute.",
            json!({ "url": { "type": "string" }, "note": { "type": "string" } }),
            &["url"],
        ),
        tool(
            "get_config",
            "Options of scandaglio.toml with current value, default and explanation; secret keys are not shown.",
            json!({ "section": { "type": "string", "description": "Only this section (crawl, search, ai, gpu…)" } }),
            &[],
        ),
        tool(
            "set_config",
            "Changes an option of scandaglio.toml (e.g. crawl.max_per_host, search.weight_title, ui.lang). The value is checked before saving; lists are written comma-separated.",
            json!({ "option": { "type": "string", "description": "section.key" }, "value": { "type": "string" } }),
            &["option", "value"],
        ),
        tool(
            "start_job",
            "Starts a job: crawl, refresh (update), index (rebuild), index_new (new pages only), vectors (semantic vectors), quality (text quality scores), import (Common Crawl). One at a time for jobs that write.",
            json!({ "kind": { "type": "string", "enum": ["crawl", "refresh", "index", "index_new", "vectors", "quality", "import"] } }),
            &["kind"],
        ),
        tool("job_status", "Running jobs and the last lines of their logs.", json!({}), &[]),
    ]
}

fn settings(ctx: &Ctx) -> Result<Settings> {
    Settings::open(&ctx.data)
}

fn config_path(ctx: &Ctx) -> std::path::PathBuf {
    ctx.config.clone().unwrap_or_else(|| crate::config::exe_dir().unwrap_or_default().join(crate::config::FILE_NAME))
}

fn get_config(ctx: &Ctx, a: &Value) -> Result<String> {
    let text = std::fs::read_to_string(config_path(ctx)).unwrap_or_default();
    let only = a["section"].as_str();
    let mut out = Vec::new();
    for s in form::describe(&text)? {
        if only.is_some_and(|o| o != s.name) {
            continue;
        }
        for f in s.fields {
            let value = if f.kind == Kind::Secret { if f.secret_set { "(set)".to_string() } else { String::new() } } else { f.value };
            out.push(json!({ "option": f.name, "value": value, "default": if f.kind == Kind::Secret { String::new() } else { f.default }, "help": f.help }));
        }
    }
    Ok(serde_json::to_string_pretty(&out)?)
}

fn set_config(ctx: &Ctx, a: &Value) -> Result<String> {
    let option = a["option"].as_str().context("missing option")?;
    let value = a["value"].as_str().map(String::from).or_else(|| a.get("value").map(|v| v.to_string())).context("missing value")?;
    let path = config_path(ctx);
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let field = form::describe(&old)?.into_iter().flat_map(|s| s.fields).find(|f| f.name == option).ok_or_else(|| anyhow!("unknown option: {option}"))?;
    let value = if field.kind == Kind::List { value.split([',', '\n']).map(str::trim).collect::<Vec<_>>().join("\n") } else { value };
    let new = form::apply(&old, &HashMap::from([(option.to_string(), value)]))?;
    if new != old {
        form::write(&path, &new)?;
    }
    Ok(format!("{option} saved; the public server applies it within 5 seconds, jobs from their next start"))
}

fn start_job(ctx: &Ctx, a: &Value) -> Result<String> {
    let kind = a["kind"].as_str().context("missing kind")?;
    let args: Vec<&str> = match kind {
        "crawl" => vec!["crawl"],
        "refresh" => vec!["refresh"],
        "index" => vec!["index"],
        "index_new" => vec!["index", "--new"],
        "vectors" => vec!["vectors"],
        "quality" => vec!["quality"],
        "import" => vec!["import", "all"],
        other => bail!("unknown job: {other}"),
    };
    let lock = match kind {
        "vectors" => crate::lock::VECTORS,
        "quality" => crate::quality::LOCK,
        _ => crate::lock::WRITER,
    };
    if let Some(pid) = crate::lock::Lock::holder(&ctx.data, lock) {
        bail!("a job is already running (process {pid}): try again when it finishes (job_status)");
    }
    let exe = std::env::current_exe()?;
    let exe = match crate::gpu::cuda_exe() {
        Some(c) if kind == "vectors" && matches!(crate::gpu::plan(&crate::gpu::detect(), true), crate::gpu::Plan::Gpu { .. }) => c,
        _ => exe,
    };
    let logs = ctx.data.join("logs");
    std::fs::create_dir_all(&logs)?;
    let log = logs.join(format!("{kind}-{}-mcp.log", chrono::Local::now().format("%Y%m%d-%H%M%S")));
    let out = std::fs::File::create(&log)?;
    let mut cmd = Command::new(exe);
    if let Some(c) = &ctx.config {
        cmd.arg("--config").arg(c);
    }
    cmd.arg("--data").arg(&ctx.data).args(&args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        cmd.process_group(0);
    }
    let child = cmd.stdin(Stdio::null()).stdout(out.try_clone()?).stderr(out).spawn()?;
    Ok(format!("job {kind} started (process {}), log {}", child.id(), log.display()))
}

fn job_status(ctx: &Ctx) -> Result<String> {
    let mut logs: Vec<_> = std::fs::read_dir(ctx.data.join("logs")).map(|r| r.flatten().collect()).unwrap_or_default();
    logs.sort_by_key(|e: &std::fs::DirEntry| std::cmp::Reverse(e.metadata().and_then(|m| m.modified()).ok()));
    let recent: Vec<Value> = logs
        .iter()
        .take(3)
        .map(|e| {
            let text = std::fs::read_to_string(e.path()).unwrap_or_default();
            let tail: Vec<&str> = text.lines().rev().take(3).collect();
            json!({ "log": e.file_name().to_string_lossy(), "last_lines": tail.into_iter().rev().collect::<Vec<_>>() })
        })
        .collect();
    Ok(serde_json::to_string_pretty(&json!({
        "writer_job_pid": crate::lock::Lock::holder(&ctx.data, crate::lock::WRITER),
        "vectors_job_pid": crate::lock::Lock::holder(&ctx.data, crate::lock::VECTORS),
        "recent_logs": recent
    }))?)
}

pub fn call(ctx: &mut Ctx, name: &str, a: &Value) -> Result<String> {
    match name {
        "list_weights" => Ok(serde_json::to_string_pretty(
            &settings(ctx)?.boosts()?.iter().map(|b| json!({ "site": b.site, "weight": b.weight, "note": b.note })).collect::<Vec<_>>(),
        )?),
        "set_weight" => {
            let site = settings::normalize_site(a["site"].as_str().context("missing site")?).context("invalid site")?;
            let w = a["weight"].as_f64().context("missing weight")?;
            anyhow::ensure!((0.0..=10.0).contains(&w), "the weight ranges from 0 to 10");
            settings(ctx)?.set_boost(&site, w, a["note"].as_str().unwrap_or(""))?;
            Ok(format!("weight of {site}: {w}"))
        }
        "delete_weight" => {
            let site = settings::normalize_site(a["site"].as_str().context("missing site")?).context("invalid site")?;
            settings(ctx)?.delete_boost(&site)?;
            Ok(format!("weight of {site} removed"))
        }
        "list_suggestions" => Ok(serde_json::to_string_pretty(
            &settings(ctx)?.suggestions()?.iter().map(|s| json!({ "url": s.url, "status": s.status, "source": s.source, "note": s.note })).collect::<Vec<_>>(),
        )?),
        "add_suggestion" => {
            let u = crate::urlnorm::parse_abs(a["url"].as_str().context("missing url")?).context("invalid URL")?;
            let added = settings(ctx)?.add_suggestion(u.as_str(), a["note"].as_str().unwrap_or(""), "mcp", settings::APPROVED)?;
            Ok(if added { format!("{u} suggested and approved") } else { format!("{u} was already among the suggestions") })
        }
        "get_config" => get_config(ctx, a),
        "set_config" => set_config(ctx, a),
        "start_job" => start_job(ctx, a),
        "job_status" => job_status(ctx),
        other => Err(anyhow!("unknown tool: {other}")),
    }
}
