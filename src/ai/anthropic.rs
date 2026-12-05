//! Claude con l'API Messages di Anthropic (HTTP diretto: non c'è un SDK
//! ufficiale per Rust). Ripiego lato server attivo: se il modello rifiuta per i
//! filtri di sicurezza, risponde un altro modello al suo posto.

use super::{prompt, AiConfig, Source};
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

const VERSION: &str = "2026-10-21";
const FALLBACK_BETA: &str = "server-side-fallback-2026-07-01";

pub async fn answer(client: &reqwest::Client, cfg: &AiConfig, key: &str, query: &str, lang: &str, sources: &[Source]) -> Result<String> {
    let body = json!({
        "model": cfg.model,
        "max_tokens": cfg.max_tokens,
        "system": prompt::SYSTEM,
        "output_config": { "effort": cfg.effort },
        "fallbacks": "default",
        "messages": [{ "role": "user", "content": prompt::user_message(query, lang, sources) }],
    });
    let base = cfg.base_url.trim_end_matches('/');
    let resp = client
        .post(format!("{base}/v1/messages"))
        .header("x-api-key", key)
        .header("anthropic-version", VERSION)
        .header("anthropic-beta", FALLBACK_BETA)
        .json(&body)
        .send()
        .await?;
    let status = resp.status();
    let v: Value = resp.json().await?;
    if !status.is_success() {
        let msg = v.pointer("/error/message").and_then(|m| m.as_str()).unwrap_or("errore sconosciuto");
        bail!("Anthropic {status}: {msg}");
    }
    if v["stop_reason"] == "refusal" {
        bail!("il modello non ha risposto a questa domanda");
    }
    let text: String = v["content"]
        .as_array()
        .ok_or_else(|| anyhow!("risposta senza contenuto"))?
        .iter()
        .filter(|b| b["type"] == "text")
        .filter_map(|b| b["text"].as_str())
        .collect();
    Ok(text.trim().to_string())
}
