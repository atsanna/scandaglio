// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! AI-generated answer above the results, optional and off by default. With
//! Claude (Anthropic API) or with an OpenAI-compatible model, local ones too.
//! When enabled, the query and excerpts of the top results are sent to the
//! chosen provider.

mod anthropic;
pub mod markdown;
mod openai;
pub mod prompt;
mod sse;

use anyhow::{bail, Result};
use serde::Deserialize;
use std::time::Duration;
use tokio::sync::mpsc::UnboundedSender;

#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct AiConfig {
    pub enabled: bool,
    /// "anthropic" or "openai" (any compatible server).
    pub provider: String,
    pub model: String,
    /// The key itself, written in the configuration (empty = api_key_env is used).
    pub api_key: String,
    /// Environment variable holding the key (empty for local models without a key).
    pub api_key_env: String,
    pub base_url: String,
    pub max_tokens: u32,
    /// Anthropic only: low, medium, high, xhigh, max.
    pub effort: String,
    pub timeout_secs: u64,
    /// Maximum answers per minute, against unexpected costs.
    pub max_per_minute: u32,
}

/// A valid environment variable name: uppercase letters, digits and underscores.
pub fn is_env_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

impl AiConfig {
    /// The key to use: ai.api_key, otherwise the environment variable (or the
    /// same line in the .env file next to the configuration). If api_key_env
    /// holds a key instead of a variable name, that key is used.
    pub fn key(&self) -> String {
        if !self.api_key.trim().is_empty() {
            return self.api_key.trim().to_string();
        }
        let env = self.api_key_env.trim();
        if env.is_empty() {
            String::new()
        } else if is_env_name(env) {
            std::env::var(env).ok().or_else(|| crate::config::dotenv(env)).unwrap_or_default()
        } else {
            env.to_string()
        }
    }
}

/// A source: title, URL and text of a result.
pub struct Source {
    pub title: String,
    pub url: String,
    pub text: String,
}

/// Asks the configured model for the answer, written in language `lang`
/// ("English (en)"), after the `history` turns. The pieces of text arrive on
/// `tx` as they come; the result is the whole text.
pub async fn stream(cfg: &AiConfig, history: &[prompt::Turn], query: &str, lang: &str, sources: &[Source], tx: &UnboundedSender<String>) -> Result<String> {
    if sources.is_empty() {
        bail!("no sources");
    }
    let key = cfg.key();
    // The limit applies to waiting (connection, silence between pieces), not to
    // the whole answer: a local model that is slow but active is not cut off.
    let wait = Duration::from_secs(cfg.timeout_secs);
    let client = reqwest::Client::builder().connect_timeout(wait.min(Duration::from_secs(15))).read_timeout(wait).build()?;
    let messages = prompt::messages(history, query, lang, sources);
    // A network error before the first piece arrives (DNS, connection) is retried once.
    match call(cfg, &client, &key, &messages, tx).await {
        Err(e) if is_connect(&e) => {
            tokio::time::sleep(Duration::from_secs(1)).await;
            call(cfg, &client, &key, &messages, tx).await
        }
        other => other,
    }
}

fn is_connect(e: &anyhow::Error) -> bool {
    e.downcast_ref::<reqwest::Error>().is_some_and(|r| r.is_connect() || r.is_timeout() && r.is_request())
}

async fn call(cfg: &AiConfig, client: &reqwest::Client, key: &str, messages: &[prompt::Message], tx: &UnboundedSender<String>) -> Result<String> {
    let key = key.to_string();
    let client = client.clone();
    match cfg.provider.as_str() {
        "anthropic" => {
            if key.is_empty() {
                // Never the value in the message: it could be a key pasted into the wrong field.
                bail!("missing key: set it in ai.api_key (admin panel, Configuration) or in an environment variable named by ai.api_key_env");
            }
            anthropic::stream(&client, cfg, &key, messages, tx).await
        }
        "openai" => openai::stream(&client, cfg, &key, messages, tx).await,
        other => bail!("unknown AI provider: {other}"),
    }
}
