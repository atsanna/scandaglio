//! Scaricamento del modello multilingual-e5-small da Hugging Face
//! (scandaglio modello), in data/models/multilingual-e5-small/.

use anyhow::{Context, Result};
use std::io::Write;
use std::path::{Path, PathBuf};
use tracing::info;

pub const MODEL_DIR: &str = "models/multilingual-e5-small";
const BASE: &str = "https://huggingface.co/intfloat/multilingual-e5-small/resolve/main";
const FILES: [&str; 3] = ["config.json", "tokenizer.json", "model.safetensors"];

pub fn model_dir(data: &Path) -> PathBuf {
    data.join(MODEL_DIR)
}

/// Il modello è completo e utilizzabile.
pub fn is_present(data: &Path) -> bool {
    FILES.iter().all(|f| model_dir(data).join(f).is_file())
}

/// Scarica i file mancanti, mostrando l'avanzamento.
pub async fn download(data: &Path) -> Result<()> {
    let dir = model_dir(data);
    std::fs::create_dir_all(&dir)?;
    let client = reqwest::Client::builder().user_agent(crate::crawl::user_agent()).build()?;
    for f in FILES {
        let target = dir.join(f);
        if target.is_file() {
            info!("{f}: già presente");
            continue;
        }
        let url = format!("{BASE}/{f}");
        let mut resp = client.get(&url).send().await?.error_for_status().with_context(|| format!("scaricamento di {url}"))?;
        let total = resp.content_length().unwrap_or(0);
        let tmp = target.with_extension("part");
        let mut out = std::fs::File::create(&tmp)?;
        let (mut done, mut last) = (0u64, 0u64);
        while let Some(chunk) = resp.chunk().await? {
            out.write_all(&chunk)?;
            done += chunk.len() as u64;
            if total > 0 && done - last > total / 10 {
                last = done;
                info!("{f}: {} di {} MB", done / 1_048_576, total / 1_048_576);
            }
        }
        out.flush()?;
        std::fs::rename(&tmp, &target)?;
        info!("{f}: {} MB scaricati", done / 1_048_576);
    }
    info!("modello pronto in {}", dir.display());
    Ok(())
}
