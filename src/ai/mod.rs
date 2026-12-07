// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Risposta generata da un'AI in cima ai risultati, opzionale e spenta di
//! default. Con Claude (API Anthropic) o con un modello compatibile OpenAI,
//! anche locale. Quando è accesa, domanda e brani dei primi risultati vengono
//! inviati al fornitore scelto.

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

/// Chiede la risposta al modello configurato, scritta nella lingua `lang`
/// ("English (en)"), dopo i turni `history`. I pezzi di testo arrivano su `tx`
/// man mano; il risultato è il testo intero.
pub async fn stream(cfg: &AiConfig, history: &[prompt::Turn], query: &str, lang: &str, sources: &[Source], tx: &UnboundedSender<String>) -> Result<String> {
    if sources.is_empty() {
        bail!("nessuna fonte");
    }
    let key = cfg.key();
    // Il limite vale per l'attesa (connessione, silenzio fra un pezzo e l'altro),
    // non per tutta la risposta: un modello locale lento ma attivo non viene interrotto.
    let wait = Duration::from_secs(cfg.timeout_secs);
    let client = reqwest::Client::builder().connect_timeout(wait.min(Duration::from_secs(15))).read_timeout(wait).build()?;
    let messages = prompt::messages(history, query, lang, sources);
    // Un errore di rete prima che arrivi il primo pezzo (DNS, connessione) si riprova una volta.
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
                // Mai il valore nel messaggio: potrebbe essere una chiave incollata nel campo sbagliato.
                bail!("manca la chiave: impostala in ai.api_key (amministrazione, Configurazione) o in una variabile d'ambiente indicata da ai.api_key_env");
            }
            anthropic::stream(&client, cfg, &key, messages, tx).await
        }
        "openai" => openai::stream(&client, cfg, &key, messages, tx).await,
        other => bail!("fornitore AI sconosciuto: {other}"),
    }
}
