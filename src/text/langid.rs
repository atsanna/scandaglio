// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Riconoscimento della lingua di un testo (crawl.lang_model): il modello
//! fastText lid.176 (176 lingue, circa 1 MB, licenza CC BY-SA 3.0) se è in
//! data/models/lid.176/, altrimenti whatlang. lid.176 è molto più preciso sui
//! testi brevi (titoli, pagine con poco testo, documenti corti); il modello si
//! scarica con `scandaglio modello lingua` e si carica una volta sola.

use crate::text::iso3_to_2;
use anyhow::Result;
use fasttext_pure_rs::FastText;
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};
use tracing::{info, warn};

pub const MODEL_DIR: &str = "models/lid.176";
pub const MODEL_FILE: &str = "lid.176.ftz";
/// Il modello quantizzato pubblicato da Meta (fastText, «Language identification»).
const MODEL_URL: &str = "https://dl.fbaipublicfiles.com/fasttext/supervised-models/lid.176.ftz";
const MODEL_SIZE: u64 = 938_013;
const MODEL_SHA256: &str = "8f3472cfe8738a7b6099e8e999c3cbfae0dcd15696aac7d7738a8039db603e83";
/// Caratteri letti da fastText: oltre non cambia la risposta, costa solo tempo.
const FASTTEXT_CHARS: usize = 2000;

/// Valori di crawl.lang_model.
pub const MODES: [&str; 3] = ["auto", "fasttext", "whatlang"];

/// Lingua riconosciuta: codice a due lettere (tre dove non esiste) e se la
/// risposta è sicura (fastText: probabilità almeno crawl.lang_min_prob;
/// whatlang: il suo giudizio di affidabilità).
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

/// Lingua del testo, col riconoscitore scelto in configurazione.
pub fn detect(text: &str) -> Option<Guess> {
    let cfg = crate::config::current();
    let model = if cfg.crawl.lang_model == "whatlang" { None } else { model_for(&model_path(&cfg.data), &cfg.crawl.lang_model) };
    detect_with(model.as_deref(), text, cfg.crawl.lang_min_prob as f32)
}

/// Lingua del testo con il modello dato, o con whatlang se non c'è.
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

/// Il modello caricato e il percorso da cui viene (None se mancava).
static LOADED: RwLock<Option<(PathBuf, Option<Arc<FastText>>)>> = RwLock::new(None);

/// Il modello in `path`, caricato al primo uso; se manca o non si legge,
/// None (si usa whatlang) con un solo messaggio.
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
        let msg = format!("riconoscimento della lingua: {} assente, uso whatlang (per scaricarlo: scandaglio modello lingua)", path.display());
        if mode == "fasttext" { warn!("{msg}") } else { info!("{msg}") }
        return None;
    }
    match FastText::load(path) {
        Ok(m) => {
            info!("riconoscimento della lingua: fastText lid.176 ({})", path.display());
            Some(Arc::new(m))
        }
        Err(e) => {
            warn!("riconoscimento della lingua: {} non leggibile ({e}), uso whatlang", path.display());
            None
        }
    }
}

/// Scarica il modello lid.176 in data/models/lid.176/ (con ripresa), se manca,
/// e ne controlla dimensione e SHA-256.
pub async fn download(data: &Path) -> Result<()> {
    let dest = model_path(data);
    if dest.is_file() {
        info!("{MODEL_FILE}: già presente");
        return Ok(());
    }
    std::fs::create_dir_all(dest.parent().unwrap())?;
    let n = crate::maps::fetch::download(&crate::maps::fetch::client()?, MODEL_URL, &dest, MODEL_FILE).await?;
    let hash = sha256_file(&dest)?;
    if n != MODEL_SIZE || hash != MODEL_SHA256 {
        let _ = std::fs::remove_file(&dest);
        anyhow::bail!("{MODEL_FILE}: file diverso dall'atteso ({n} byte, SHA-256 {hash}), tolto");
    }
    // Che si carichi davvero, prima di dirlo pronto.
    if let Err(e) = FastText::load(&dest) {
        let _ = std::fs::remove_file(&dest);
        anyhow::bail!("{MODEL_FILE}: modello non leggibile ({e}), tolto");
    }
    info!("modello della lingua pronto in {} (fastText lid.176, licenza CC BY-SA 3.0)", dest.display());
    Ok(())
}

fn sha256_file(path: &Path) -> Result<String> {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    std::io::copy(&mut std::fs::File::open(path)?, &mut h)?;
    Ok(h.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

/// Con crawl.lang_model = "fasttext" scarica il modello se manca, prima dei
/// lavori che leggono le pagine; se non riesce entro un minuto si va avanti con
/// whatlang (lo scaricamento a metà riprende la volta dopo).
pub async fn ensure_model(data: &Path) {
    if crate::config::current().crawl.lang_model == "fasttext" && !is_present(data) {
        match tokio::time::timeout(std::time::Duration::from_secs(60), download(data)).await {
            Ok(Ok(())) => {}
            Ok(Err(e)) => warn!("modello della lingua non scaricato: {e:#}; uso whatlang"),
            Err(_) => warn!("modello della lingua non scaricato in un minuto; uso whatlang"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Il modello per le prove: SCANDAGLIO_LID176 o data/models/lid.176/ nella
    /// cartella del progetto; senza, le prove con fastText si saltano.
    fn test_model() -> Option<FastText> {
        let path = std::env::var_os("SCANDAGLIO_LID176")
            .map(PathBuf::from)
            .unwrap_or_else(|| model_path(&Path::new(env!("CARGO_MANIFEST_DIR")).join("data")));
        if !path.is_file() {
            eprintln!("modello lid.176 assente ({}): prova con fastText saltata", path.display());
            return None;
        }
        Some(FastText::load(&path).expect("lid.176 non leggibile"))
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
    fn frasi_brevi_con_fasttext() {
        let Some(m) = test_model() else { return };
        for (lang, text) in BREVI {
            assert_eq!(detect_with(Some(&m), text, 0.5).map(|g| g.lang).as_deref(), Some(lang), "{text}");
        }
        // Testo lungo: risposta sicura.
        let g = detect_with(Some(&m), "La Sardegna è un'isola del Mediterraneo occidentale, la seconda per estensione dopo la Sicilia, con coste lunghe e frastagliate.", 0.5).unwrap();
        assert_eq!(g, Guess { lang: "it".into(), reliable: true });
        // Una sola parola ambigua: risposta non sicura.
        assert!(!detect_with(Some(&m), "Contatti", 0.99).unwrap().reliable);
    }

    #[test]
    fn senza_modello_whatlang() {
        let g = detect_with(None, "Il servizio di prestito interbibliotecario permette agli utenti di richiedere libri che non sono presenti nel catalogo locale.", 0.5).unwrap();
        assert_eq!(g.lang, "it");
        assert!(g.reliable);
        assert_eq!(detect_with(None, "Die Bibliothek bietet einen Fernleihdienst an, mit dem Nutzer Bücher bestellen können.", 0.5).unwrap().lang, "de");
        assert_eq!(detect_with(None, "12345 678", 0.5), None);
        // Un modello assente non si carica: si resta su whatlang.
        let dir = std::env::temp_dir().join(format!("scandaglio-lid-{}", std::process::id()));
        assert!(model_for(&model_path(&dir), "auto").is_none());
        assert!(model_for(&model_path(&dir), "fasttext").is_none());
    }
}
