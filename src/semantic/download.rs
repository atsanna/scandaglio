// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Model download from Hugging Face (scandaglio model): the semantic model
//! multilingual-e5-small into data/models/multilingual-e5-small/ and the
//! reranker (rerank.model) into data/models/<model name>/.

use anyhow::{Context, Result};
use std::io::Write;
use std::path::{Path, PathBuf};
use tracing::info;

pub const MODEL_DIR: &str = "models/multilingual-e5-small";
const BASE: &str = "https://huggingface.co/intfloat/multilingual-e5-small/resolve/main";
/// Files of a model: configuration, tokenizer and weights (the same for both models).
const FILES: [&str; 3] = ["config.json", "tokenizer.json", "model.safetensors"];

pub fn model_dir(data: &Path) -> PathBuf {
    data.join(MODEL_DIR)
}

/// The semantic model is complete and usable.
pub fn is_present(data: &Path) -> bool {
    complete(&model_dir(data))
}

/// Reranker folder: the last part of its Hugging Face name
/// ("cross-encoder/mmarco-mMiniLMv2-L12-H384-v1" → models/mmarco-mMiniLMv2-L12-H384-v1).
pub fn rerank_dir(data: &Path, model: &str) -> PathBuf {
    let name = model.trim().trim_end_matches('/').rsplit('/').next().unwrap_or("").replace("..", "");
    data.join("models").join(if name.is_empty() { "reranker" } else { &name })
}

/// The given reranker is complete and usable.
pub fn rerank_present(data: &Path, model: &str) -> bool {
    complete(&rerank_dir(data, model))
}

fn complete(dir: &Path) -> bool {
    FILES.iter().all(|f| dir.join(f).is_file())
}

/// Downloads the missing files of the semantic model, showing progress.
pub async fn download(data: &Path) -> Result<()> {
    fetch(&model_dir(data), BASE).await
}

/// Downloads the missing files of the reranker `model` (Hugging Face name).
pub async fn download_rerank(data: &Path, model: &str) -> Result<()> {
    let model = model.trim().trim_matches('/');
    anyhow::ensure!(model.contains('/') && !model.contains(".."), "rerank.model must be a Hugging Face name such as \"author/model\"");
    fetch(&rerank_dir(data, model), &format!("https://huggingface.co/{model}/resolve/main")).await
}

async fn fetch(dir: &Path, base: &str) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let client = reqwest::Client::builder().user_agent(crate::crawl::user_agent()).build()?;
    for f in FILES {
        let target = dir.join(f);
        if target.is_file() {
            info!("{f}: already present");
            continue;
        }
        let url = format!("{base}/{f}");
        let mut resp = client.get(&url).send().await?.error_for_status().with_context(|| format!("downloading {url}"))?;
        let total = resp.content_length().unwrap_or(0);
        let tmp = target.with_extension("part");
        let mut out = std::fs::File::create(&tmp)?;
        let (mut done, mut last) = (0u64, 0u64);
        while let Some(chunk) = resp.chunk().await? {
            out.write_all(&chunk)?;
            done += chunk.len() as u64;
            if total > 0 && done - last > total / 10 {
                last = done;
                info!("{f}: {} of {} MB", done / 1_048_576, total / 1_048_576);
            }
        }
        out.flush()?;
        std::fs::rename(&tmp, &target)?;
        info!("{f}: {} MB downloaded", done / 1_048_576);
    }
    info!("model ready in {}", dir.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reranker_folder() {
        let d = Path::new("/dati");
        assert_eq!(rerank_dir(d, "cross-encoder/mmarco-mMiniLMv2-L12-H384-v1"), PathBuf::from("/dati/models/mmarco-mMiniLMv2-L12-H384-v1"));
        assert_eq!(rerank_dir(d, " BAAI/bge-reranker-base/ "), PathBuf::from("/dati/models/bge-reranker-base"));
        assert_eq!(rerank_dir(d, ""), PathBuf::from("/dati/models/reranker"));
        assert_eq!(rerank_dir(d, "a/.."), PathBuf::from("/dati/models/reranker"));
    }
}
