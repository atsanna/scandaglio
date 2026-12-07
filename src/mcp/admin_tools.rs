// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Strumenti MCP di configurazione (solo con mcp.allow_admin): pesi dei siti,
//! segnalazioni, opzioni di scandaglio.toml (con lo stesso controllo della
//! pagina Configurazione, chiavi mascherate) e avvio dei lavori.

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
        tool("list_weights", "Pesi dei siti: >1 promuove fra i primi risultati, <1 retrocede, 0 esclude.", json!({}), &[]),
        tool(
            "set_weight",
            "Imposta il peso di un sito e dei suoi sottodomini (1 = normale, 0 = escluso). Vale subito sul server pubblico.",
            json!({ "site": { "type": "string" }, "weight": { "type": "number", "minimum": 0, "maximum": 10 }, "note": { "type": "string" } }),
            &["site", "weight"],
        ),
        tool("delete_weight", "Toglie il peso di un sito (torna normale).", json!({ "site": { "type": "string" } }), &["site"]),
        tool("list_suggestions", "Siti segnalati per l'indicizzazione e il loro stato.", json!({}), &[]),
        tool(
            "add_suggestion",
            "Segnala un sito o una pagina da indicizzare (già approvata): entra nel prossimo crawl, o entro un minuto in quello in corso.",
            json!({ "url": { "type": "string" }, "note": { "type": "string" } }),
            &["url"],
        ),
        tool(
            "get_config",
            "Opzioni di scandaglio.toml con valore attuale, predefinito e spiegazione; le chiavi segrete non si mostrano.",
            json!({ "section": { "type": "string", "description": "Solo questa sezione (crawl, search, ai, gpu…)" } }),
            &[],
        ),
        tool(
            "set_config",
            "Cambia un'opzione di scandaglio.toml (es. crawl.max_per_host, search.weight_title, ui.lang). Il valore si controlla prima di salvare; le liste si scrivono separate da virgole.",
            json!({ "option": { "type": "string", "description": "sezione.chiave" }, "value": { "type": "string" } }),
            &["option", "value"],
        ),
        tool(
            "start_job",
            "Avvia un lavoro: crawl, refresh (aggiorna), index (ricostruzione), index_new (solo pagine nuove), vectors (vettori semantici), quality (punteggi di qualità dei testi), import (Common Crawl). Uno alla volta per i lavori che scrivono.",
            json!({ "kind": { "type": "string", "enum": ["crawl", "refresh", "index", "index_new", "vectors", "quality", "import"] } }),
            &["kind"],
        ),
        tool("job_status", "Lavori in corso e ultime righe dei loro registri.", json!({}), &[]),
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
            let value = if f.kind == Kind::Secret { if f.secret_set { "(impostata)".to_string() } else { String::new() } } else { f.value };
            out.push(json!({ "option": f.name, "value": value, "default": if f.kind == Kind::Secret { String::new() } else { f.default }, "help": f.help }));
        }
    }
    Ok(serde_json::to_string_pretty(&out)?)
}

fn set_config(ctx: &Ctx, a: &Value) -> Result<String> {
    let option = a["option"].as_str().context("manca option")?;
    let value = a["value"].as_str().map(String::from).or_else(|| a.get("value").map(|v| v.to_string())).context("manca value")?;
    let path = config_path(ctx);
    let old = std::fs::read_to_string(&path).unwrap_or_default();
    let field = form::describe(&old)?.into_iter().flat_map(|s| s.fields).find(|f| f.name == option).ok_or_else(|| anyhow!("opzione sconosciuta: {option}"))?;
    let value = if field.kind == Kind::List { value.split([',', '\n']).map(str::trim).collect::<Vec<_>>().join("\n") } else { value };
    let new = form::apply(&old, &HashMap::from([(option.to_string(), value)]))?;
    if new != old {
        form::write(&path, &new)?;
    }
    Ok(format!("{option} salvata; il server pubblico la applica entro 5 secondi, i lavori dal loro prossimo avvio"))
}

fn start_job(ctx: &Ctx, a: &Value) -> Result<String> {
    let kind = a["kind"].as_str().context("manca kind")?;
    let args: Vec<&str> = match kind {
        "crawl" => vec!["crawl"],
        "refresh" => vec!["aggiorna"],
        "index" => vec!["index"],
        "index_new" => vec!["index", "--nuove"],
        "vectors" => vec!["vettori"],
        "quality" => vec!["qualita"],
        "import" => vec!["importa", "tutti"],
        other => bail!("lavoro sconosciuto: {other}"),
    };
    let lock = match kind {
        "vectors" => crate::lock::VECTORS,
        "quality" => crate::quality::LOCK,
        _ => crate::lock::WRITER,
    };
    if let Some(pid) = crate::lock::Lock::holder(&ctx.data, lock) {
        bail!("c'è già un lavoro in corso (processo {pid}): riprova quando finisce (job_status)");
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
    Ok(format!("lavoro {kind} avviato (processo {}), registro {}", child.id(), log.display()))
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
            let site = settings::normalize_site(a["site"].as_str().context("manca site")?).context("sito non valido")?;
            let w = a["weight"].as_f64().context("manca weight")?;
            anyhow::ensure!((0.0..=10.0).contains(&w), "il peso va da 0 a 10");
            settings(ctx)?.set_boost(&site, w, a["note"].as_str().unwrap_or(""))?;
            Ok(format!("peso di {site}: {w}"))
        }
        "delete_weight" => {
            let site = settings::normalize_site(a["site"].as_str().context("manca site")?).context("sito non valido")?;
            settings(ctx)?.delete_boost(&site)?;
            Ok(format!("peso di {site} tolto"))
        }
        "list_suggestions" => Ok(serde_json::to_string_pretty(
            &settings(ctx)?.suggestions()?.iter().map(|s| json!({ "url": s.url, "status": s.status, "source": s.source, "note": s.note })).collect::<Vec<_>>(),
        )?),
        "add_suggestion" => {
            let u = crate::urlnorm::parse_abs(a["url"].as_str().context("manca url")?).context("indirizzo non valido")?;
            let added = settings(ctx)?.add_suggestion(u.as_str(), a["note"].as_str().unwrap_or(""), "mcp", settings::APPROVED)?;
            Ok(if added { format!("{u} segnalato e approvato") } else { format!("{u} era già fra le segnalazioni") })
        }
        "get_config" => get_config(ctx, a),
        "set_config" => set_config(ctx, a),
        "start_job" => start_job(ctx, a),
        "job_status" => job_status(ctx),
        other => Err(anyhow!("strumento sconosciuto: {other}")),
    }
}
