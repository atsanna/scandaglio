//! Risposta generata da un'AI in cima ai risultati, opzionale e spenta di
//! default. Con Claude (API Anthropic) o con un modello compatibile OpenAI,
//! anche locale. Quando è accesa, domanda e brani dei primi risultati vengono
//! inviati al fornitore scelto.

mod anthropic;
pub mod markdown;
mod openai;
mod prompt;

use anyhow::{bail, Result};
use serde::Deserialize;
use std::time::Duration;

#[derive(Deserialize, Debug, Clone)]
#[serde(deny_unknown_fields)]
pub struct AiConfig {
    pub enabled: bool,
    /// "anthropic" oppure "openai" (qualsiasi server compatibile).
    pub provider: String,
    pub model: String,
    /// La chiave stessa, scritta nella configurazione (vuota = si usa api_key_env).
    pub api_key: String,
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

/// Un nome di variabile d'ambiente valido: lettere maiuscole, cifre e trattini bassi.
pub fn is_env_name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 64 && s.chars().all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

impl AiConfig {
    /// La chiave da usare: ai.api_key, altrimenti la variabile d'ambiente (o la
    /// stessa riga nel file .env accanto alla configurazione). Se in
    /// api_key_env c'è una chiave invece del nome di una variabile, vale quella.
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

/// Una fonte: titolo, indirizzo e testo di un risultato.
pub struct Source {
    pub title: String,
    pub url: String,
    pub text: String,
}

/// Chiede la risposta al modello configurato, scritta nella lingua `lang` ("English (en)").
pub async fn answer(cfg: &AiConfig, query: &str, lang: &str, sources: &[Source]) -> Result<String> {
    if sources.is_empty() {
        bail!("nessuna fonte");
    }
    let key = cfg.key();
    let client = reqwest::Client::builder().timeout(Duration::from_secs(cfg.timeout_secs)).build()?;
    match cfg.provider.as_str() {
        "anthropic" => {
            if key.is_empty() {
                // Mai il valore nel messaggio: potrebbe essere una chiave incollata nel campo sbagliato.
                bail!("manca la chiave: impostala in ai.api_key (amministrazione, Configurazione) o in una variabile d'ambiente indicata da ai.api_key_env");
            }
            anthropic::answer(&client, cfg, &key, query, lang, sources).await
        }
        "openai" => openai::answer(&client, cfg, &key, query, lang, sources).await,
        other => bail!("fornitore AI sconosciuto: {other}"),
    }
}
