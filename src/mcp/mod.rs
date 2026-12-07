// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! MCP (Model Context Protocol) server over stdin/stdout: `scandaglio mcp`.
//! Assistants (Claude Code, Claude Desktop and other MCP clients) start it as a
//! process and use it to search the index, read pages and, if mcp.allow_admin
//! is true, configure Scandaglio and start its jobs.
//! JSON-RPC 2.0 messages, one per line; logs go to stderr.

mod admin_tools;
mod tools;

use anyhow::Result;
use serde_json::{json, Value};
use std::io::{BufRead, Write};
use std::path::{Path, PathBuf};

const VERSIONS: &[&str] = &["2025-06-18", "2025-03-26", "2024-11-05"];

pub struct Ctx {
    pub data: PathBuf,
    pub config: Option<PathBuf>,
    pub engine: Option<std::sync::Arc<crate::search::Engine>>,
}

fn reply(id: &Value, result: Result<Value, (i64, String)>) -> Value {
    match result {
        Ok(r) => json!({ "jsonrpc": "2.0", "id": id, "result": r }),
        Err((code, msg)) => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": msg } }),
    }
}

fn handle(ctx: &mut Ctx, msg: &Value) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let method = msg["method"].as_str().unwrap_or("");
    let params = msg.get("params").cloned().unwrap_or(json!({}));
    let res = match method {
        "initialize" => {
            let asked = params["protocolVersion"].as_str().unwrap_or("");
            let v = if VERSIONS.contains(&asked) { asked } else { VERSIONS[0] };
            Ok(json!({
                "protocolVersion": v,
                "capabilities": { "tools": {} },
                "serverInfo": { "name": "scandaglio", "version": env!("CARGO_PKG_VERSION") },
                "instructions": "Scandaglio search engine: search to query the index, get_page to read the text of a page; the configuration tools really change the engine."
            }))
        }
        "ping" => Ok(json!({})),
        "tools/list" => Ok(json!({ "tools": tools::list() })),
        "tools/call" => {
            let name = params["name"].as_str().unwrap_or("");
            let args = params.get("arguments").cloned().unwrap_or(json!({}));
            Ok(match tools::call(ctx, name, &args) {
                Ok(text) => json!({ "content": [{ "type": "text", "text": text }] }),
                Err(e) => json!({ "content": [{ "type": "text", "text": format!("{e:#}") }], "isError": true }),
            })
        }
        _ => Err((-32601, format!("unknown method: {method}"))),
    };
    Some(reply(&id, res))
}

/// Server loop: reads requests from stdin until the client closes.
pub fn serve(data: &Path, config: Option<PathBuf>) -> Result<()> {
    let engine = crate::search::Engine::open(&data.join("index")).ok().map(|e| {
        e.set_boosts(crate::search::Boosts::load(data).unwrap_or_default());
        std::sync::Arc::new(e)
    });
    let mut ctx = Ctx { data: data.to_path_buf(), config, engine };
    tracing::info!("MCP server ready on stdin/stdout");
    let stdin = std::io::stdin();
    let mut out = std::io::stdout().lock();
    for line in stdin.lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Value>(&line) {
            Ok(msg) => handle(&mut ctx, &msg),
            Err(e) => Some(reply(&Value::Null, Err((-32700, format!("invalid JSON: {e}"))))),
        };
        if let Some(a) = answer {
            writeln!(out, "{a}")?;
            out.flush()?;
        }
    }
    Ok(())
}
