// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Language identification of a text (crawl.lang_model): the fastText model
//! lid.176 (176 languages, about 1 MB, CC BY-SA 3.0 license) if it is in
//! data/models/lid.176/, otherwise whatlang. lid.176 is much more accurate on
//! short texts (titles, pages with little text, short documents); the model is
//! downloaded with `scandaglio model language` and loaded only once.

use crate::text::iso3_to_2;
use anyhow::Result;
use fasttext_pure_rs::FastText;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use tracing::{info, warn};

pub const MODEL_DIR: &str = "models/lid.176";
pub const MODEL_FILE: &str = "lid.176.ftz";
/// The quantized model published by Meta (fastText, "Language identification").
const MODEL_URL: &str = "https://dl.fbaipublicfiles.com/fasttext/supervised-models/lid.176.ftz";
const MODEL_SIZE: u64 = 938_013;
const MODEL_SHA256: &str = "8f3472cfe8738a7b6099e8e999c3cbfae0dcd15696aac7d7738a8039db603e83";
/// Characters read by fastText: more does not change the answer, it only costs time.
const FASTTEXT_CHARS: usize = 2000;

/// Values of crawl.lang_model.
pub const MODES: [&str; 3] = ["auto", "fasttext", "whatlang"];

/// Detected language: two-letter code (three where none exists) and whether the
/// answer is reliable (fastText: probability at least crawl.lang_min_prob;
/// whatlang: its own reliability judgement).
#[derive(Debug, Clone, PartialEq)]
pub struct Guess {
    pub lang: String,
    pub reliable: bool,
}

pub fn model_path(data: &Path) -> PathBuf {
    data.join(MODEL_DIR).join(MODEL_FILE)
}

pub fn is_present(data: &Path) -> bool {
    model_path(data).is_file()
}

/// Language of the text, using the detector chosen in the configuration.
pub fn detect(text: &str) -> Option<Guess> {
    let cfg = crate::config::current();
    let model = if cfg.crawl.lang_model == "whatlang" { None } else { model_for(&model_path(&cfg.data), &cfg.crawl.lang_model) };
    detect_with(model.as_deref(), text, cfg.crawl.lang_min_prob as f32)
}

/// Language of the text using the given model, or whatlang if there is none.
pub fn detect_with(model: Option<&FastText>, text: &str, min_prob: f32) -> Option<Guess> {
    if !text.chars().any(char::is_alphabetic) {
        return None;
    }
    match model {
        Some(m) => {
            let end = text.char_indices().nth(FASTTEXT_CHARS).map_or(text.len(), |(i, _)| i);
            let best = m.predict(&text[..end], 1, 0.0).ok()?.into_iter().next()?;
            let lang = best.label.strip_prefix("__label__").unwrap_or(&best.label).to_string();
            Some(Guess { lang, reliable: best.probability >= min_prob })
        }
        None => whatlang::detect(text).map(|i| Guess { lang: iso3_to_2(i.lang().code()).to_string(), reliable: i.is_reliable() }),
    }
}

/// The loaded model and the path it comes from (None if it was missing).
static LOADED: RwLock<Option<(PathBuf, Option<Arc<FastText>>)>> = RwLock::new(None);

/// The model at `path`, loaded on first use; if it is missing or unreadable,
/// None (whatlang is used) with a single message.
fn model_for(path: &Path, mode: &str) -> Option<Arc<FastText>> {
    if let Some((p, m)) = LOADED.read().unwrap().as_ref()
        && p == path
    {
        return m.clone();
    }
    let mut w = LOADED.write().unwrap();
    if let Some((p, m)) = w.as_ref()
        && p == path
    {
        return m.clone();
    }
    let model = load(path, mode);
    *w = Some((path.to_path_buf(), model.clone()));
    model
}

fn load(path: &Path, mode: &str) -> Option<Arc<FastText>> {
    if !path.is_file() {
        let msg = format!("language detection: {} missing, using whatlang (to download it: scandaglio model language)", path.display());
        if mode == "fasttext" { warn!("{msg}") } else { info!("{msg}") }
        return None;
    }
    match FastText::load(path) {
        Ok(m) => {
            info!("language detection: fastText lid.176 ({})", path.display());
            Some(Arc::new(m))
        }
        Err(e) => {
            warn!("language detection: {} unreadable ({e}), using whatlang", path.display());
            None
        }
    }
}

/// Downloads the lid.176 model into data/models/lid.176/ (resumable), if missing,
/// and checks its size and SHA-256.
pub async fn download(data: &Path) -> Result<()> {
    let dest = model_path(data);
    if dest.is_file() {
        info!("{MODEL_FILE}: already present");
        return Ok(());
    }
    std::fs::create_dir_all(dest.parent().unwrap())?;
    let n = crate::maps::fetch::download(&crate::maps::fetch::client()?, MODEL_URL, &dest, MODEL_FILE).await?;
    let hash = sha256_file(&dest)?;
    if n != MODEL_SIZE || hash != MODEL_SHA256 {
        let _ = std::fs::remove_file(&dest);
        anyhow::bail!("{MODEL_FILE}: file differs from the expected one ({n} bytes, SHA-256 {hash}), removed");
    }
    // Make sure it actually loads before declaring it ready.
    if let Err(e) = FastText::load(&dest) {
        let _ = std::fs::remove_file(&dest);
        anyhow::bail!("{MODEL_FILE}: model unreadable ({e}), removed");
    }
    info!("language model ready in {} (fastText lid.176, CC BY-SA 3.0 license)", dest.display());
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    std::io::copy(&mut std::fs::File::open(path)?, &mut h)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// With crawl.lang_model = "fasttext", downloads the model if missing, before the
/// jobs that read pages; if it does not succeed within a minute, whatlang is used
/// (a partial download resumes the next time).
pub async fn ensure_model(data: &Path) {
    if crate::config::current().crawl.lang_model == "fasttext" && !is_present(data) {
        match tokio::time::timeout(std::time::Duration::from_secs(60), download(data)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => warn!("language model not downloaded: {e:#}; using whatlang"),
            Err(_) => warn!("language model not downloaded within a minute; using whatlang"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The model for the tests: SCANDAGLIO_LID176 or data/models/lid.176/ in the
    /// project folder; without it, the fastText tests are skipped.
    fn test_model() -> Option<FastText> {
        let path = std::env::var_os("SCANDAGLIO_LID176")
            .map(PathBuf::from)
            .unwrap_or_else(|| model_path(&Path::new(env!("CARGO_MANIFEST_DIR")).join("data")));
        if !path.is_file() {
            eprintln!("lid.176 model missing ({}): fastText test skipped", path.display());
            return None;
        }
        Some(FastText::load(&path).expect("lid.176 unreadable"))
    }

    const BREVI: [(&str, &str); 18] = [
        ("it", "Orari di apertura della biblioteca comunale"),
        ("it", "Previsioni meteo per domani a Cagliari"),
        ("it", "Dove si trova la stazione dei treni?"),
        ("en", "Opening hours of the public library"),
        ("en", "How to renew your passport online"),
        ("en", "Where is the train station?"),
        ("fr", "Horaires d'ouverture de la bibliothèque"),
        ("fr", "Comment renouveler son passeport"),
        ("fr", "Où se trouve la gare?"),
        ("de", "Öffnungszeiten der Stadtbibliothek"),
        ("de", "Wie verlängere ich meinen Reisepass"),
        ("de", "Wo ist der Bahnhof?"),
        ("es", "Horario de apertura de la biblioteca"),
        ("es", "¿Dónde está la estación de tren?"),
        ("es", "Ofertas de empleo para ingenieros"),
        ("pt", "Horário de funcionamento da biblioteca"),
        ("pt", "Previsão do tempo para amanhã"),
        ("pt", "Ofertas de emprego para engenheiros"),
    ];

    #[test]
    fn short_sentences_with_fasttext() {
        let Some(m) = test_model() else { return };
        for (lang, text) in BREVI {
            assert_eq!(detect_with(Some(&m), text, 0.5).map(|g| g.lang).as_deref(), Some(lang), "{text}");
        }
        // Long text: reliable answer.
        let g = detect_with(Some(&m), "La Sardegna è un'isola del Mediterraneo occidentale, la seconda per estensione dopo la Sicilia, con coste lunghe e frastagliate.", 0.5).unwrap();
        assert_eq!(g, Guess { lang: "it".into(), reliable: true });
        // A single ambiguous word: unreliable answer.
        assert!(!detect_with(Some(&m), "Contatti", 0.99).unwrap().reliable);
    }

    #[test]
    fn without_model_whatlang() {
        let g = detect_with(None, "Il servizio di prestito interbibliotecario permette agli utenti di richiedere libri che non sono presenti nel catalogo locale.", 0.5).unwrap();
        assert_eq!(g.lang, "it");
        assert!(g.reliable);
        assert_eq!(detect_with(None, "Die Bibliothek bietet einen Fernleihdienst an, mit dem Nutzer Bücher bestellen können.", 0.5).unwrap().lang, "de");
        assert_eq!(detect_with(None, "12345 678", 0.5), None);
        // A missing model is not loaded: whatlang stays in use.
        let dir = std::env::temp_dir().join(format!("scandaglio-lid-{}", std::process::id()));
        assert!(model_for(&model_path(&dir), "auto").is_none());
        assert!(model_for(&model_path(&dir), "fasttext").is_none());
    }
}
