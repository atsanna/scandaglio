// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Modelli con API compatibile OpenAI (chat/completions), in streaming:
//! Ollama, llama.cpp, LM Studio, vLLM in locale, o servizi remoti con lo stesso formato.

use super::{prompt, sse::SseLines, AiConfig};
use anyhow::{bail, Result};
use serde_json::{json, Value};
use tokio::sync::mpsc::UnboundedSender;

/// Manda i pezzi di testo su `tx` man mano che arrivano; restituisce il testo intero.
pub async fn stream(client: &reqwest::Client, cfg: &AiConfig, key: &str, messages: &[prompt::Message], tx: &UnboundedSender<String>) -> Result<String> {
    let mut msgs = vec![json!({ "role": "system", "content": prompt::SYSTEM })];
    msgs.extend(messages.iter().map(|m| json!({ "role": m.role, "content": m.content })));
    let body = json!({ "model": cfg.model, "max_tokens": cfg.max_tokens, "stream": true, "messages": msgs });
    let base = cfg.base_url.trim_end_matches('/');
    let mut req = client.post(format!("{base}/chat/completions")).json(&body);
    if !key.is_empty() {
        req = req.bearer_auth(key);
    }
    let mut resp = req.send().await?;
    let status = resp.status();
    if !status.is_success() {
        let v: Value = resp.json().await.unwrap_or_default();
        let msg = v.pointer("/error/message").and_then(|m| m.as_str()).unwrap_or("errore sconosciuto");
        bail!("modello {status}: {msg}");
    }
    let (mut lines, mut text, mut think) = (SseLines::default(), String::new(), Think::default());
    while let Some(chunk) = resp.chunk().await? {
        for data in lines.push(&chunk) {
            if data == "[DONE]" {
                return Ok(text.trim().to_string());
            }
            let Ok(v) = serde_json::from_str::<Value>(&data) else { continue };
            if let Some(t) = v.pointer("/choices/0/delta/content").and_then(|c| c.as_str()) {
                let t = think.filter(t);
                if !t.is_empty() {
                    text.push_str(&t);
                    let _ = tx.send(t);
                }
            }
        }
    }
    Ok(text.trim().to_string())
}

/// Toglie il ragionamento <think>…</think> che alcuni modelli locali scrivono prima della risposta.
#[derive(Default)]
struct Think {
    buf: String,
    inside: bool,
    decided: bool,
}

impl Think {
    fn filter(&mut self, piece: &str) -> String {
        self.buf.push_str(piece);
        if !self.decided {
            let start = self.buf.trim_start();
            if start.len() < 7 && "<think>".starts_with(start) {
                return String::new();
            }
            self.decided = true;
            self.inside = start.starts_with("<think>");
        }
        if self.inside {
            let Some(i) = self.buf.find("</think>") else { return String::new() };
            self.inside = false;
            self.buf = self.buf[i + 8..].trim_start().to_string();
        }
        std::mem::take(&mut self.buf)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn senza_ragionamento() {
        let mut t = Think::default();
        let out: String = ["<thi", "nk>pensa", " ancora</th", "ink>\nRisposta", " [1]."].iter().map(|p| t.filter(p)).collect();
        assert_eq!(out, "Risposta [1].");
        let mut t = Think::default();
        assert_eq!(["Ciao", " mondo"].iter().map(|p| t.filter(p)).collect::<String>(), "Ciao mondo");
    }
}
