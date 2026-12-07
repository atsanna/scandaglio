// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Claude con l'API Messages di Anthropic (HTTP diretto: non c'è un SDK
//! ufficiale per Rust), in streaming. Ripiego lato server attivo: se il
//! modello rifiuta per i filtri di sicurezza, risponde un altro modello.

use super::{prompt, sse::SseLines, AiConfig};
use anyhow::{bail, Result};
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedSender;

const VERSION: &str = "2026-10-21";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

/// Manda i pezzi di testo su `tx` man mano che arrivano; restituisce il testo intero.
pub async fn stream(client: &reqwest::Client, cfg: &AiConfig, key: &str, messages: &[prompt::Message], tx: &UnboundedSender<String>) -> Result<String> {
    let msgs: Vec<Value> = messages.iter().map(|m| json!({ "role": m.role, "content": m.content })).collect();
    let body = json!({
        "model": cfg.model,
        "max_tokens": cfg.max_tokens,
        "system": prompt::SYSTEM,
        "output_config": { "effort": cfg.effort },
        "fallbacks": "default",
        "stream": true,
        "messages": msgs,
    });
    let base = cfg.base_url.trim_end_matches('/');
    let mut resp = client
        .post(format!("{base}/v1/messages"))
        .header("x-api-key", key)
        .header("anthropic-version", VERSION)
        .header("anthropic-beta", FALLBACK_BETA)
        .json(&body)
        .send()
        .await?;
    let status = resp.status();
    if !status.is_success() {
        let v: Value = resp.json().await.unwrap_or_default();
        let msg = v.pointer("/error/message").and_then(|m| m.as_str()).unwrap_or("errore sconosciuto");
        bail!("Anthropic {status}: {msg}");
    }
    let (mut lines, mut text) = (SseLines::default(), String::new());
    while let Some(chunk) = resp.chunk().await? {
        for data in lines.push(&chunk) {
            let Ok(v) = serde_json::from_str::<Value>(&data) else { continue };
            match v["type"].as_str() {
                Some("content_block_delta") if v["delta"]["type"] == "text_delta" => {
                    let t = v["delta"]["text"].as_str().unwrap_or("");
                    text.push_str(t);
                    let _ = tx.send(t.to_string());
                }
                Some("message_delta") if v["delta"]["stop_reason"] == "refusal" => bail!("il modello non ha risposto a questa domanda"),
                Some("error") => bail!("Anthropic: {}", v.pointer("/error/message").and_then(|m| m.as_str()).unwrap_or("errore")),
                _ => {}
            }
        }
    }
    Ok(text.trim().to_string())
}
