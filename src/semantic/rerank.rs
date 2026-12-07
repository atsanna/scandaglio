// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Cross-encoder for reranking the top results: an XLM-RoBERTa model with a
//! classification head (for example
//! cross-encoder/mmarco-mMiniLMv2-L12-H384-v1) reads query and passage together
//! and gives a relevance score. It is more precise than vectors, which compare
//! texts read separately, but it must be computed pair by pair: that is why it
//! is used only on the top results.

use anyhow::{anyhow, bail, Result};
use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::xlm_roberta::{Config, XLMRobertaForSequenceClassification};
use std::path::Path;
use tokenizers::{Encoding, Tokenizer, TruncationDirection};

/// Maximum query tokens (longer queries are truncated).
const QUERY_TOKENS: usize = 64;

pub struct CrossEncoder {
    model: XLMRobertaForSequenceClassification,
    tokenizer: Tokenizer,
    device: Device,
    /// Output labels: 1 (score) or 2 (not relevant, relevant).
    labels: usize,
    pad_id: u32,
    /// Maximum length of a pair accepted by the model.
    max_len: usize,
}

/// The parts of config.json needed besides the model ones.
#[derive(serde::Deserialize)]
struct Extra {
    #[serde(default)]
    model_type: String,
    #[serde(default)]
    id2label: std::collections::HashMap<String, String>,
}

impl CrossEncoder {
    /// Loads the model from folder `dir`, on GPU `gpu` if given.
    pub fn load(dir: &Path, gpu: Option<u32>) -> Result<Self> {
        let text = std::fs::read_to_string(dir.join("config.json"))?;
        let extra: Extra = serde_json::from_str(&text)?;
        if !matches!(extra.model_type.as_str(), "xlm-roberta" | "roberta") {
            bail!("architecture \"{}\" not supported: an XLM-RoBERTa cross-encoder is required", extra.model_type);
        }
        let config: Config = serde_json::from_str(&text)?;
        let labels = extra.id2label.len().max(1);
        if labels > 2 {
            bail!("the model has {labels} labels: it is not a reranker");
        }
        let mut tokenizer = Tokenizer::from_file(dir.join("tokenizer.json")).map_err(|e| anyhow!("tokenizer: {e}"))?;
        // Truncation and padding are done here, pair by pair.
        tokenizer.with_padding(None);
        tokenizer.with_truncation(None).map_err(|e| anyhow!("tokenizer: {e}"))?;
        let device = match gpu {
            None => Device::Cpu,
            #[cfg(feature = "cuda")]
            Some(i) => Device::new_cuda(i as usize)?,
            #[cfg(not(feature = "cuda"))]
            Some(_) => bail!("this build was compiled without CUDA"),
        };
        // SAFETY: the weights file is not modified while it is memory-mapped.
        let vb = unsafe { VarBuilder::from_mmaped_safetensors(&[dir.join("model.safetensors")], DType::F32, &device)? };
        let model = XLMRobertaForSequenceClassification::new(labels, &config, vb)?;
        let max_len = config.max_position_embeddings.saturating_sub(config.pad_token_id as usize + 1).clamp(16, 512);
        Ok(CrossEncoder { model, tokenizer, device, labels, pad_id: config.pad_token_id, max_len })
    }

    fn encode(&self, text: &str, max: usize) -> Result<Encoding> {
        let mut e = self.tokenizer.encode(text, false).map_err(|e| anyhow!("tokenizer: {e}"))?;
        e.truncate(max, 0, TruncationDirection::Right);
        // The truncated overflow is not needed (post_process would process it for nothing).
        drop(e.take_overflowing());
        Ok(e)
    }

    /// Relevance scores (logits: higher means more relevant) of the passages
    /// for the query; each passage is truncated to `passage_tokens` tokens.
    pub fn score(&self, query: &str, passages: &[String], passage_tokens: usize) -> Result<Vec<f32>> {
        if passages.is_empty() {
            return Ok(vec![]);
        }
        let q = self.encode(query, QUERY_TOKENS)?;
        // Query, passage and 4 special tokens (<s> query </s></s> passage </s>) within the model maximum.
        let room = self.max_len.saturating_sub(q.len() + 4).clamp(1, passage_tokens.max(1));
        let mut pairs = Vec::with_capacity(passages.len());
        for p in passages {
            let p = self.encode(p, room)?;
            pairs.push(self.tokenizer.post_process(q.clone(), Some(p), true).map_err(|e| anyhow!("tokenizer: {e}"))?);
        }
        let (n, len) = (pairs.len(), pairs.iter().map(|e| e.len()).max().unwrap_or(0));
        let mut ids = Vec::with_capacity(n * len);
        let mut mask = Vec::with_capacity(n * len);
        for e in &pairs {
            ids.extend_from_slice(e.get_ids());
            mask.extend(std::iter::repeat_n(1u32, e.len()));
            ids.extend(std::iter::repeat_n(self.pad_id, len - e.len()));
            mask.extend(std::iter::repeat_n(0u32, len - e.len()));
        }
        let ids = Tensor::from_vec(ids, (n, len), &self.device)?;
        let mask = Tensor::from_vec(mask, (n, len), &self.device)?;
        let types = ids.zeros_like()?;
        let logits = self.model.forward(&ids, &mask, &types)?.to_dtype(DType::F32)?.to_vec2::<f32>()?;
        Ok(logits.into_iter().map(|l| if self.labels == 2 { l[1] - l[0] } else { l[0] }).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Manual test with the downloaded model:
    /// SCANDAGLIO_RERANK_DIR=data/models/mmarco-mMiniLMv2-L12-H384-v1 cargo test --release rerank_measure -- --ignored --nocapture
    #[test]
    #[ignore]
    fn rerank_measure() {
        let dir = std::env::var("SCANDAGLIO_RERANK_DIR").expect("SCANDAGLIO_RERANK_DIR");
        let m = CrossEncoder::load(Path::new(&dir), None).unwrap();
        let q = "come si cucina la carbonara";
        let good = "Spaghetti alla carbonara: la ricetta originale. Si cuociono gli spaghetti, si rosola il guanciale, si mescolano uova, pecorino e pepe e si condisce la pasta fuori dal fuoco.".to_string();
        let bad = "Orari dei treni regionali in Sardegna: partenze e arrivi della stazione di Cagliari, biglietti e abbonamenti.".to_string();
        let s = m.score(q, &[good.clone(), bad.clone()], 128).unwrap();
        println!("relevant {:.2}, not relevant {:.2}", s[0], s[1]);
        assert!(s[0] > s[1]);
        let long = format!("{good} {}", "La cucina romana tradizionale usa ingredienti semplici e di stagione. ".repeat(40));
        for tokens in [64, 128, 256] {
            for batch in [5, 10, 30] {
                let passages = vec![long.clone(); 30];
                let t = std::time::Instant::now();
                for c in passages.chunks(batch) {
                    m.score(q, c, tokens).unwrap();
                }
                println!("30 pairs, {tokens} tokens, batches of {batch}: {} ms", t.elapsed().as_millis());
            }
        }
    }
}
