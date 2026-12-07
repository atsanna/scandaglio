// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Vector computation with multilingual-e5-small: tokens, BERT model, mean
//! over the real tokens, normalization. Pages are prefixed with "passage: ",
//! queries with "query: ", as the model requires.

use super::download::model_dir;
use anyhow::{anyhow, Result};
use candle_core::{DType, Device, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::bert::{BertModel, Config};
use std::path::Path;
use tokenizers::{PaddingParams, PaddingStrategy, Tokenizer, TruncationParams};

pub const DIM: usize = 384;

pub struct Embedder {
    model: BertModel,
    tokenizer: Tokenizer,
    device: Device,
}

impl Embedder {
    /// Loads the model on the CPU; `max_tokens` truncates long texts.
    pub fn load(data: &Path, max_tokens: usize) -> Result<Self> {
        Self::load_on(data, max_tokens, None)
    }

    /// Like `load`, on GPU `gpu` if given (only in the CUDA build).
    pub fn load_on(data: &Path, max_tokens: usize, gpu: Option<u32>) -> Result<Self> {
        let dir = model_dir(data);
        let config: Config = serde_json::from_str(&std::fs::read_to_string(dir.join("config.json"))?)?;
        let mut tokenizer = Tokenizer::from_file(dir.join("tokenizer.json")).map_err(|e| anyhow!("tokenizer: {e}"))?;
        tokenizer
            .with_truncation(Some(TruncationParams { max_length: max_tokens, ..Default::default() }))
            .map_err(|e| anyhow!("tokenizer: {e}"))?;
        tokenizer.with_padding(Some(PaddingParams { strategy: PaddingStrategy::BatchLongest, ..Default::default() }));
        let device = match gpu {
            None => Device::Cpu,
            #[cfg(feature = "cuda")]
            Some(i) => Device::new_cuda(i as usize)?,
            #[cfg(not(feature = "cuda"))]
            Some(_) => anyhow::bail!("this build was compiled without CUDA"),
        };
        // SAFETY: the weights file is not modified while it is memory-mapped.
        let vb = unsafe { VarBuilder::from_mmaped_safetensors(&[dir.join("model.safetensors")], DType::F32, &device)? };
        let model = BertModel::load(vb, &config)?;
        Ok(Embedder { model, tokenizer, device })
    }

    /// Normalized vectors (length 1) of a group of texts.
    pub fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let enc = self.tokenizer.encode_batch(texts.to_vec(), true).map_err(|e| anyhow!("tokenizer: {e}"))?;
        let n = enc.len();
        let len = enc.first().map_or(0, |e| e.get_ids().len());
        let ids: Vec<u32> = enc.iter().flat_map(|e| e.get_ids().to_vec()).collect();
        let mask: Vec<u32> = enc.iter().flat_map(|e| e.get_attention_mask().to_vec()).collect();
        let ids = Tensor::from_vec(ids, (n, len), &self.device)?;
        let mask = Tensor::from_vec(mask, (n, len), &self.device)?;
        let types = ids.zeros_like()?;
        let out = self.model.forward(&ids, &types, Some(&mask))?; // (n, len, 384)
        // Mean over the real tokens only (not the padding ones).
        let m = mask.to_dtype(DType::F32)?.unsqueeze(2)?;
        let summed = out.broadcast_mul(&m)?.sum(1)?;
        let counts = m.sum(1)?;
        let mean = summed.broadcast_div(&counts)?;
        let norm = mean.sqr()?.sum_keepdim(1)?.sqrt()?;
        let unit = mean.broadcast_div(&norm)?;
        Ok(unit.to_vec2::<f32>()?)
    }

    pub fn embed_query(&self, q: &str) -> Result<Vec<f32>> {
        Ok(self.embed(&[format!("query: {q}")])?.pop().unwrap_or_default())
    }
}
