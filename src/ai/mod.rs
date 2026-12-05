//! Risposta generata da un'AI in cima ai risultati, opzionale e spenta di
//! default. Con Claude (API Anthropic) o con un modello compatibile OpenAI,
//! anche locale. Quando è accesa, domanda e brani dei primi risultati vengono
//! inviati al fornitore scelto.

mod anthropic;
mod openai;
mod prompt;

use anyhow::{bail, Result};
use serde::Deserialize;
use std::time::Duration;

#[derive(Deserialize, Debug, Clone)]
#[serde(default, deny_unknown_fields)]
pub struct AiConfig {
    pub enabled: bool,
    /// "anthropic" oppure "openai" (qualsiasi server compatibile).
    pub provider: String,
    pub model: String,
    /// Variabile d'ambiente con la chiave (vuota per i modelli locali senza chiave).
    pub api_key_env: String,
    pub base_url: String,
    pub max_tokens: u32,
    /// Solo Anthropic: low, medium, high, xhigh, max.
    pub effort: String,
    pub timeout_secs: u64,
    /// Risposte al massimo al minuto, contro i costi imprevisti.
    pub max_per_minute: u32,
}

impl Default for AiConfig {
    fn default() -> Self {
        AiConfig {
            enabled: false,
            provider: "anthropic".into(),
            model: "claude-opus-5-5".into(),
            api_key_env: "ANTHROPIC_API_KEY".into(),
            base_url: "https://api.anthropic.com".into(),
            max_tokens: 8000,
            effort: "low".into(),
            timeout_secs: 60,
            max_per_minute: 20,
        }
    }
}

/// Una fonte: titolo, indirizzo e testo di un risultato.
pub struct Source {
    pub title: String,
    pub url: String,
    pub text: String,
}

/// Chiede la risposta al modello configurato.
pub async fn answer(cfg: &AiConfig, query: &str, sources: &[Source]) -> Result<String> {
    if sources.is_empty() {
        bail!("nessuna fonte");
    }
    let key = if cfg.api_key_env.is_empty() { String::new() } else { std::env::var(&cfg.api_key_env).unwrap_or_default() };
    let client = reqwest::Client::builder().timeout(Duration::from_secs(cfg.timeout_secs)).build()?;
    match cfg.provider.as_str() {
        "anthropic" => {
            if key.is_empty() {
                bail!("manca la chiave: imposta la variabile d'ambiente {}", cfg.api_key_env);
            }
            anthropic::answer(&client, cfg, &key, query, sources).await
        }
        "openai" => openai::answer(&client, cfg, &key, query, sources).await,
        other => bail!("fornitore AI sconosciuto: {other}"),
    }
}
