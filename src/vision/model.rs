// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! The image–text model (SigLIP family, with candle): the vision part turns an
//! image into a vector, the text part does the same with the query, in the same
//! space; an image and a text that resemble each other have nearby vectors. The
//! two parts are loaded separately: the `scandaglio images` job uses only the
//! vision part, the server only the text part.

use anyhow::{anyhow, Context, Result};
use candle_core::{DType, Device, Module, Tensor};
use candle_nn::VarBuilder;
use candle_transformers::models::siglip;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use tokenizers::{PaddingParams, PaddingStrategy, Tokenizer, TruncationParams};

/// Files of a SigLIP model on Hugging Face.
pub const FILES: [&str; 5] = ["config.json", "preprocessor_config.json", "tokenizer.json", "special_tokens_map.json", "model.safetensors"];

/// Text tokens (the length the model was trained with).
const TEXT_TOKENS: usize = 64;

/// Model folder: the last part of the name on Hugging Face
/// ("google/siglip2-base-patch16-256" → data/models/siglip2-base-patch16-256).
pub fn model_dir(data: &Path, model: &str) -> PathBuf {
    let name = model.trim().trim_end_matches('/').rsplit('/').next().unwrap_or("").replace("..", "");
    data.join("models").join(if name.is_empty() { "immagini" } else { &name })
}

/// The given model is complete and usable.
pub fn is_present(data: &Path, model: &str) -> bool {
    let dir = model_dir(data, model);
    FILES.iter().all(|f| dir.join(f).is_file())
}

/// Size of the model's image vectors (from its config.json).
pub fn dim(data: &Path, model: &str) -> Result<usize> {
    Ok(read_config(&model_dir(data, model))?.vision_config.hidden_size)
}

/// How to prepare the images (preprocessor_config.json).
#[derive(Deserialize, Clone, Debug)]
struct Prep {
    size: Size,
    image_mean: [f32; 3],
    image_std: [f32; 3],
    /// Resize filter as in PIL: 2 bilinear, 3 bicubic.
    #[serde(default = "bilinear")]
    resample: u32,
    #[serde(default = "rescale")]
    rescale_factor: f32,
}

#[derive(Deserialize, Clone, Debug)]
struct Size {
    height: u32,
    width: u32,
}

fn bilinear() -> u32 {
    2
}

fn rescale() -> f32 {
    1.0 / 255.0
}

fn read_config(dir: &Path) -> Result<siglip::Config> {
    let text = std::fs::read_to_string(dir.join("config.json")).context("config.json of the image model")?;
    Ok(serde_json::from_str(&text)?)
}

fn device(gpu: Option<u32>) -> Result<Device> {
    Ok(match gpu {
        None => Device::Cpu,
        #[cfg(feature = "cuda")]
        Some(i) => Device::new_cuda(i as usize)?,
        #[cfg(not(feature = "cuda"))]
        Some(_) => anyhow::bail!("this build was compiled without CUDA"),
    })
}

fn weights(dir: &Path, dtype: DType, device: &Device) -> Result<VarBuilder<'static>> {
    // SAFETY: the weights file is not modified while it is memory-mapped.
    Ok(unsafe { VarBuilder::from_mmaped_safetensors(&[dir.join("model.safetensors")], dtype, device)? })
}

/// Normalises each row (length 1), so the dot product is the cosine similarity.
fn unit_rows(t: &Tensor) -> Result<Vec<Vec<f32>>> {
    let t = t.to_dtype(DType::F32)?;
    let norm = t.sqr()?.sum_keepdim(1)?.sqrt()?;
    Ok(t.broadcast_div(&norm)?.to_vec2::<f32>()?)
}

/// The vision part: images → vectors.
pub struct ImageEncoder {
    model: siglip::VisionModel,
    prep: Prep,
    device: Device,
}

impl ImageEncoder {
    /// Loads the vision part on the CPU or on GPU `gpu`.
    pub fn load(data: &Path, model: &str, gpu: Option<u32>) -> Result<Self> {
        let dir = model_dir(data, model);
        let cfg = read_config(&dir)?;
        let prep: Prep = serde_json::from_str(&std::fs::read_to_string(dir.join("preprocessor_config.json"))?)?;
        let device = device(gpu)?;
        let vb = weights(&dir, DType::F32, &device)?;
        let model = siglip::VisionModel::new(&cfg.vision_config, true, vb.pp("vision_model"))?;
        Ok(ImageEncoder { model, prep, device })
    }

    /// Image size the model expects (in pixels).
    pub fn side(&self) -> (u32, u32) {
        (self.prep.size.width, self.prep.size.height)
    }

    /// Resizes and normalises an already decoded image: values per channel (RGB)
    /// and per row, as the model wants. Can be called from several threads.
    pub fn prepare(&self, img: &image::DynamicImage) -> Vec<f32> {
        prepare(img, &self.prep)
    }

    /// Normalised vectors of a batch of images prepared with `prepare`.
    pub fn embed(&self, pixels: &[Vec<f32>]) -> Result<Vec<Vec<f32>>> {
        if pixels.is_empty() {
            return Ok(vec![]);
        }
        let (w, h) = self.side();
        let flat: Vec<f32> = pixels.iter().flat_map(|p| p.iter().copied()).collect();
        let t = Tensor::from_vec(flat, (pixels.len(), 3, h as usize, w as usize), &self.device)?;
        unit_rows(&self.model.forward(&t)?)
    }
}

fn prepare(img: &image::DynamicImage, p: &Prep) -> Vec<f32> {
    use image::imageops::FilterType;
    let filter = match p.resample {
        3 => FilterType::CatmullRom,
        0 => FilterType::Nearest,
        _ => FilterType::Triangle,
    };
    let (w, h) = (p.size.width, p.size.height);
    // Images with transparency are laid on a white background, as readers see them.
    let rgb = flatten_on_white(img);
    let small = image::imageops::resize(&rgb, w, h, filter);
    let plane = (w * h) as usize;
    let mut out = vec![0f32; 3 * plane];
    for (i, px) in small.pixels().enumerate() {
        for c in 0..3 {
            out[c * plane + i] = (px[c] as f32 * p.rescale_factor - p.image_mean[c]) / p.image_std[c];
        }
    }
    out
}

fn flatten_on_white(img: &image::DynamicImage) -> image::RgbImage {
    if !img.color().has_alpha() {
        return img.to_rgb8();
    }
    let rgba = img.to_rgba8();
    image::RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let p = rgba.get_pixel(x, y);
        let a = p[3] as u32;
        let mix = |c: u8| ((c as u32 * a + 255 * (255 - a)) / 255) as u8;
        image::Rgb([mix(p[0]), mix(p[1]), mix(p[2])])
    })
}

/// The text part: queries → vectors.
pub struct TextEncoder {
    model: siglip::TextModel,
    tokenizer: Tokenizer,
    device: Device,
    /// The model's scale and bias: logit = cosine × scale + bias.
    scale: f32,
    bias: f32,
}

impl TextEncoder {
    /// Loads the text part on the CPU (queries are short: that is more than enough).
    pub fn load(data: &Path, model: &str) -> Result<Self> {
        Self::load_as(data, model, DType::F32)
    }

    fn load_as(data: &Path, model: &str, dtype: DType) -> Result<Self> {
        let dir = model_dir(data, model);
        let cfg = read_config(&dir)?;
        let mut tokenizer = Tokenizer::from_file(dir.join("tokenizer.json")).map_err(|e| anyhow!("tokenizer: {e}"))?;
        let pad = pad_token(&dir);
        let pad_id = tokenizer.token_to_id(&pad).unwrap_or(0);
        tokenizer
            .with_truncation(Some(TruncationParams { max_length: TEXT_TOKENS, ..Default::default() }))
            .map_err(|e| anyhow!("tokenizer: {e}"))?;
        // The model reads the last token: the text must always be padded to 64 tokens, as in training.
        tokenizer.with_padding(Some(PaddingParams { strategy: PaddingStrategy::Fixed(TEXT_TOKENS), pad_id, pad_token: pad, ..Default::default() }));
        let device = Device::Cpu;
        let vb = weights(&dir, dtype, &device)?;
        let model = siglip::TextModel::new(&cfg.text_config, vb.pp("text_model"))?;
        let one = |name: &str| -> Result<f32> { Ok(vb.get(1, name)?.to_dtype(DType::F32)?.to_vec1::<f32>()?[0]) };
        let (scale, bias) = (one("logit_scale")?.exp(), one("logit_bias")?);
        Ok(TextEncoder { model, tokenizer, device, scale, bias })
    }

    /// The cosine corresponding to a model logit (images.min_logit).
    pub fn cosine_for_logit(&self, logit: f32) -> f32 {
        (logit - self.bias) / self.scale.max(1e-6)
    }

    /// Normalised vectors of some texts (lowercased, as in training).
    pub fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>> {
        let lower: Vec<String> = texts.iter().map(|t| t.trim().to_lowercase()).collect();
        let enc = self.tokenizer.encode_batch(lower, true).map_err(|e| anyhow!("tokenizer: {e}"))?;
        let ids: Vec<u32> = enc.iter().flat_map(|e| e.get_ids().to_vec()).collect();
        let ids = Tensor::from_vec(ids, (enc.len(), TEXT_TOKENS), &self.device)?;
        unit_rows(&self.model.forward(&ids)?)
    }

    pub fn embed_query(&self, q: &str) -> Result<Vec<f32>> {
        Ok(self.embed(&[q.to_string()])?.pop().unwrap_or_default())
    }
}

/// The padding token declared by the model (special_tokens_map.json).
fn pad_token(dir: &Path) -> String {
    let v: serde_json::Value = std::fs::read_to_string(dir.join("special_tokens_map.json")).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default();
    match &v["pad_token"] {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Object(o) => o.get("content").and_then(|c| c.as_str()).unwrap_or("<pad>").to_string(),
        _ => "<pad>".to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn model_folder() {
        let d = Path::new("/dati");
        assert_eq!(model_dir(d, "google/siglip2-base-patch16-256"), PathBuf::from("/dati/models/siglip2-base-patch16-256"));
        assert_eq!(model_dir(d, "a/.."), PathBuf::from("/dati/models/immagini"));
    }

    #[test]
    fn image_preparation() {
        let p = Prep { size: Size { height: 4, width: 4 }, image_mean: [0.5; 3], image_std: [0.5; 3], resample: 2, rescale_factor: 1.0 / 255.0 };
        let img = image::DynamicImage::ImageRgba8(image::RgbaImage::from_pixel(10, 6, image::Rgba([255, 0, 0, 0])));
        let v = prepare(&img, &p);
        assert_eq!(v.len(), 3 * 16);
        // Transparent on white: all white, i.e. 1 after normalisation.
        assert!(v.iter().all(|x| (x - 1.0).abs() < 1e-5));
    }

    /// Similarity test with the real model, if present: SCANDAGLIO_IMMAGINI_DATI = data
    /// folder holding the model, SCANDAGLIO_IMMAGINI_PROVA = folder of images whose
    /// name (without extension) is the right caption; optional SCANDAGLIO_IMMAGINI_MODELLO.
    #[test]
    fn similarity_with_the_real_model() {
        let (Ok(data), Ok(dir)) = (std::env::var("SCANDAGLIO_IMMAGINI_DATI"), std::env::var("SCANDAGLIO_IMMAGINI_PROVA")) else { return };
        let model = std::env::var("SCANDAGLIO_IMMAGINI_MODELLO").unwrap_or_else(|_| "google/siglip2-base-patch16-256".into());
        let data = PathBuf::from(data);
        let t0 = std::time::Instant::now();
        let img = ImageEncoder::load(&data, &model, None).unwrap();
        eprintln!("vision part loaded in {:?}", t0.elapsed());
        let t0 = std::time::Instant::now();
        let txt = TextEncoder::load(&data, &model).unwrap();
        eprintln!("text part loaded in {:?}", t0.elapsed());
        let mut files: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
        files.sort();
        let names: Vec<String> = files.iter().map(|f| f.file_stem().unwrap().to_string_lossy().replace('_', " ")).collect();
        let t0 = std::time::Instant::now();
        let pix: Vec<Vec<f32>> = files.iter().map(|f| img.prepare(&image::open(f).unwrap())).collect();
        eprintln!("{} images decoded and prepared in {:?}", files.len(), t0.elapsed());
        let t0 = std::time::Instant::now();
        let iv = img.embed(&pix).unwrap();
        eprintln!("image vectors: {:?} ({:?} per image), size {}", t0.elapsed(), t0.elapsed() / files.len() as u32, iv[0].len());
        let t0 = std::time::Instant::now();
        let one = img.embed(&pix[..1]).unwrap();
        eprintln!("a single image: {:?}", t0.elapsed());
        assert_eq!(one[0].len(), iv[0].len());
        let t0 = std::time::Instant::now();
        let tv = txt.embed(&names).unwrap();
        eprintln!("{} texts in {:?}", names.len(), t0.elapsed());
        let t0 = std::time::Instant::now();
        let _ = txt.embed_query("tramonto sul mare").unwrap();
        eprintln!("one query: {:?}", t0.elapsed());
        let dot = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| x * y).sum::<f32>();
        let mut right = 0;
        for (i, t) in tv.iter().enumerate() {
            let scores: Vec<f32> = iv.iter().map(|v| dot(t, v)).collect();
            let best = (0..scores.len()).max_by(|a, b| scores[*a].total_cmp(&scores[*b])).unwrap();
            let others = scores.iter().enumerate().filter(|(j, _)| *j != i).map(|(_, s)| *s).fold(f32::MIN, f32::max);
            eprintln!("\"{}\" → {} (right {:.3}, best of the others {:.3})", names[i], names[best], scores[i], others);
            right += (best == i) as usize;
        }
        // Queries in languages other than that of the file names: each gets its own image.
        for q in std::env::var("SCANDAGLIO_IMMAGINI_DOMANDE").unwrap_or_default().split('|').filter(|s| !s.is_empty()) {
            let v = txt.embed_query(q).unwrap();
            let mut s: Vec<(f32, &String)> = iv.iter().map(|x| dot(&v, x)).zip(&names).collect();
            s.sort_by(|a, b| b.0.total_cmp(&a.0));
            eprintln!("\"{q}\" → {} {:.3}, {} {:.3}", s[0].1, s[0].0, s[1].1, s[1].0);
        }
        assert!(right * 10 >= names.len() * 7, "only {right} of {} images recognised", names.len());
    }

    /// Speed measurements (same variables as the test above, plus SCANDAGLIO_IMMAGINI_MISURA=1).
    #[test]
    fn measure_speed() {
        let (Ok(data), Ok(dir), Ok(what)) = (std::env::var("SCANDAGLIO_IMMAGINI_DATI"), std::env::var("SCANDAGLIO_IMMAGINI_PROVA"), std::env::var("SCANDAGLIO_IMMAGINI_MISURA")) else { return };
        let model = std::env::var("SCANDAGLIO_IMMAGINI_MODELLO").unwrap_or_else(|_| "google/siglip2-base-patch16-256".into());
        let data = PathBuf::from(data);
        let gpu = std::env::var("SCANDAGLIO_IMMAGINI_GPU").ok().and_then(|s| s.parse().ok());
        // SCANDAGLIO_IMMAGINI_MISURA=testo: the text part only.
        let only_text = what == "testo";
        let img = ImageEncoder::load(&data, &model, gpu).unwrap();
        let files: Vec<PathBuf> = std::fs::read_dir(&dir).unwrap().flatten().map(|e| e.path()).collect();
        let pix: Vec<Vec<f32>> = files.iter().map(|f| img.prepare(&image::open(f).unwrap())).collect();
        for batch in [1usize, 4, 8, 16, 32].into_iter().filter(|_| !only_text) {
            let b: Vec<Vec<f32>> = pix.iter().cycle().take(batch).cloned().collect();
            let _ = img.embed(&b).unwrap();
            let t0 = std::time::Instant::now();
            for _ in 0..2 {
                let _ = img.embed(&b).unwrap();
            }
            eprintln!("batch {batch}: {:?} per image", t0.elapsed() / (2 * batch) as u32);
        }
        let t0 = std::time::Instant::now();
        for f in &files {
            let _ = img.prepare(&image::open(f).unwrap());
        }
        eprintln!("decoding and preparation: {:?} per image", t0.elapsed() / files.len() as u32);
        let reference = TextEncoder::load(&data, &model).unwrap();
        let qs = ["tramonto sul mare", "un gatto nero che dorme sul divano", "Sonnenuntergang", "ruote di una locomotiva a vapore in bianco e nero"];
        for dtype in [DType::F32, DType::F16, DType::BF16] {
            let txt = TextEncoder::load_as(&data, &model, dtype).unwrap();
            let _ = txt.embed_query("avvio").unwrap();
            let t0 = std::time::Instant::now();
            let mut worst = 1f32;
            for _ in 0..5 {
                for q in qs {
                    let a = txt.embed_query(q).unwrap();
                    let b = reference.embed_query(q).unwrap();
                    worst = worst.min(a.iter().zip(&b).map(|(x, y)| x * y).sum());
                }
            }
            eprintln!("text {dtype:?}: {:?} per query (including the reference one), minimum cosine vs F32 {worst:.4}", t0.elapsed() / 20);
        }
        let t0 = std::time::Instant::now();
        for _ in 0..20 {
            let _ = reference.embed_query("tramonto sul mare").unwrap();
        }
        eprintln!("text F32 alone: {:?} per query", t0.elapsed() / 20);
    }
}
