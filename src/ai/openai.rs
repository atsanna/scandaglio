//! Modelli con API compatibile OpenAI (chat/completions): Ollama, llama.cpp,
//! LM Studio, vLLM in locale, o servizi remoti con lo stesso formato.

use super::{prompt, AiConfig, Source};
use anyhow::{anyhow, bail, Result};
use serde_json::{json, Value};

pub async fn answer(client: &reqwest::Client, cfg: &AiConfig, key: &str, query: &str, lang: &str, sources: &[Source]) -> Result<String> {
    let body = json!({
        "model": cfg.model,
        "max_tokens": cfg.max_tokens,
        "messages": [
            { "role": "system", "content": prompt::SYSTEM },
            { "role": "user", "content": prompt::user_message(query, lang, sources) },
        ],
    });
    let base = cfg.base_url.trim_end_matches('/');
    let mut req = client.post(format!("{base}/chat/completions")).json(&body);
    if !key.is_empty() {
        req = req.bearer_auth(key);
    }
    let resp = req.send().await?;
    let status = resp.status();
    let v: Value = resp.json().await?;
    if !status.is_success() {
        let msg = v.pointer("/error/message").and_then(|m| m.as_str()).unwrap_or("errore sconosciuto");
        bail!("modello {status}: {msg}");
    }
    let text = v.pointer("/choices/0/message/content").and_then(|c| c.as_str()).ok_or_else(|| anyhow!("risposta senza testo"))?;
    Ok(text.trim().to_string())
}
