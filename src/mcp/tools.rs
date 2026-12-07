// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! MCP tools for using the engine: search, reading a page, statistics.

use super::{admin_tools, Ctx};
use crate::search::{SearchOptions, Vertical};
use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};

fn tool(name: &str, description: &str, props: Value, required: &[&str]) -> Value {
    json!({ "name": name, "description": description, "inputSchema": { "type": "object", "properties": props, "required": required } })
}

/// The tools offered (the configuration ones only with mcp.allow_admin).
pub fn list() -> Vec<Value> {
    let mut v = vec![
        tool(
            "search",
            "Searches the Scandaglio index, with the same operators as the web page (\"exact phrase\", -word, site:, lang:, filetype:, after:). Returns title, URL, snippet, language and date of the results.",
            json!({
                "query": { "type": "string", "description": "The search query" },
                "page": { "type": "integer", "minimum": 1, "description": "Results page (default 1)" },
                "lang": { "type": "string", "description": "Only pages in this language (two-letter code)" },
                "tab": { "type": "string", "enum": ["web", "news", "video"], "description": "Type of results" },
                "safe": { "type": "boolean", "description": "SafeSearch (default true)" }
            }),
            &["query"],
        ),
        tool(
            "get_page",
            "Text of a page in the index (the copy downloaded by the crawler), to read it without visiting it.",
            json!({ "url": { "type": "string" }, "max_chars": { "type": "integer", "description": "Maximum characters (default mcp.page_chars)" } }),
            &["url"],
        ),
        tool("index_stats", "Index statistics: pages, sites, languages, semantic vectors.", json!({}), &[]),
        tool(
            "similar_sites",
            "Sites whose topic is closest to the given one (according to the mean semantic vectors of their pages), with the similarity from 0 to 1.",
            json!({ "site": { "type": "string", "description": "Site name, for example www.example.com" }, "limit": { "type": "integer", "minimum": 1, "maximum": 50 } }),
            &["site"],
        ),
    ];
    if crate::config::current().mcp.allow_admin {
        v.extend(admin_tools::list());
    }
    v
}

fn engine(ctx: &Ctx) -> Result<&crate::search::Engine> {
    ctx.engine.as_deref().ok_or_else(|| anyhow!("index not available: build it with scandaglio index"))
}

fn strip_tags(s: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for c in s.chars() {
        match c {
            '<' => inside = true,
            '>' => inside = false,
            c if !inside => out.push(c),
            _ => {}
        }
    }
    out.replace("&amp;", "&").replace("&lt;", "<").replace("&gt;", ">").replace("&quot;", "\"").replace("&#39;", "'")
}

fn search(ctx: &Ctx, a: &Value) -> Result<String> {
    let q = a["query"].as_str().context("missing query")?;
    let opts = SearchOptions {
        page: a["page"].as_u64().unwrap_or(1).max(1) as usize,
        lang: a["lang"].as_str().map(String::from),
        safe: a["safe"].as_bool().unwrap_or(true),
        vertical: match a["tab"].as_str() {
            Some("news") => Vertical::News,
            Some("video") => Vertical::Video,
            _ => Vertical::All,
        },
        ..Default::default()
    };
    let r = engine(ctx)?.search(q, &opts)?;
    let hits: Vec<Value> = r
        .hits
        .iter()
        .map(|h| {
            json!({ "title": h.title, "url": h.url, "snippet": strip_tags(&h.snippet_html), "lang": h.lang,
                "published": h.published.and_then(|t| chrono::DateTime::from_timestamp(t, 0)).map(|d| d.format("%Y-%m-%d").to_string()) })
        })
        .collect();
    Ok(serde_json::to_string_pretty(&json!({ "total": r.total, "page": r.page, "suggestion": r.suggestion, "results": hits }))?)
}

/// Id of the page in the store, from its URL.
fn page_id(ctx: &Ctx, url: &str) -> Result<u64> {
    let u = crate::urlnorm::parse_abs(url).context("invalid URL")?;
    let c = crate::store::open(&ctx.data.join("crawl.db"))?;
    c.query_row("SELECT id FROM urls WHERE url = ?1", [u.as_str()], |r| r.get::<_, i64>(0))
        .or_else(|_| c.query_row("SELECT url_id FROM pages WHERE final_url = ?1", [u.as_str()], |r| r.get::<_, i64>(0)))
        .map(|i| i as u64)
        .map_err(|_| anyhow!("page not in the store: {url}"))
}

fn get_page(ctx: &Ctx, a: &Value) -> Result<String> {
    let url = a["url"].as_str().context("missing url")?;
    let id = page_id(ctx, url)?;
    let c = engine(ctx)?.cached(id)?.ok_or_else(|| anyhow!("page stored but not in the index: {url}"))?;
    let max = a["max_chars"].as_u64().map(|n| n as usize).unwrap_or(crate::config::current().mcp.page_chars);
    let text: String = c.body.chars().take(max).collect();
    Ok(serde_json::to_string_pretty(&json!({ "title": c.title, "url": c.url, "lang": c.lang, "text": text, "truncated": c.body.chars().count() > max }))?)
}

fn index_stats(ctx: &Ctx) -> Result<String> {
    let e = engine(ctx)?;
    let s = e.stats();
    let langs: Vec<Value> = s.langs.iter().take(15).map(|(l, n)| json!({ "lang": l, "pages": n })).collect();
    let build = std::fs::read_to_string(ctx.data.join("index").join(crate::index::BUILD_INFO)).ok().and_then(|t| serde_json::from_str::<Value>(&t).ok());
    Ok(serde_json::to_string_pretty(&json!({ "pages": s.docs, "sites": s.hosts, "languages": langs, "semantic_vectors": e.semantic_vectors(), "sites_with_vectors": e.site_vectors(), "build": build }))?)
}

pub fn call(ctx: &mut Ctx, name: &str, a: &Value) -> Result<String> {
    match name {
        "search" => search(ctx, a),
        "get_page" => get_page(ctx, a),
        "index_stats" => index_stats(ctx),
        "similar_sites" => {
            let site = a["site"].as_str().context("missing site")?.trim().trim_start_matches("https://").trim_start_matches("http://").trim_end_matches('/');
            let n = a["limit"].as_u64().unwrap_or(10).clamp(1, 50) as usize;
            let list: Vec<Value> = engine(ctx)?.similar_sites(site, n).into_iter().map(|(h, s)| json!({ "site": h, "similarity": (s * 1000.0).round() / 1000.0 })).collect();
            Ok(serde_json::to_string_pretty(&list)?)
        }
        other if crate::config::current().mcp.allow_admin => admin_tools::call(ctx, other, a),
        other => Err(anyhow!("unknown or not allowed tool: {other} (the configuration tools require mcp.allow_admin)")),
    }
}
