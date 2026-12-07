// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Addestramento della testa (scandaglio qualita --addestra esempi.jsonl):
//! ogni esempio (testo e punteggio da 0 a 5, una riga JSON con "text",
//! "score", "lang") passa dallo stesso modello e dallo stesso brano delle
//! pagine dell'indice (prima riga come titolo, poi il testo, come nell'import
//! da Common Crawl); sui vettori si calcola una regressione ridge, in forma
//! chiusa. Un decimo degli esempi resta fuori per scegliere la regolarizzazione
//! e misurare; `--prova` misura anche su un insieme a parte, lingua per lingua.
//! I vettori degli esempi si salvano accanto al file (.vettori) e si riusano.

use super::head::Head;
use crate::semantic::embed::DIM;
use anyhow::{Context, Result};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};
use std::time::Instant;
use tracing::info;

#[derive(Deserialize)]
pub struct Example {
    pub text: String,
    pub score: f32,
    #[serde(default)]
    pub lang: String,
}

/// Regolarizzazioni provate; vince quella con l'errore più basso sugli esempi tenuti fuori.
const LAMBDAS: [f64; 7] = [0.01, 0.03, 0.1, 0.3, 1.0, 3.0, 10.0];

pub fn read_examples(path: &Path) -> Result<Vec<Example>> {
    let f = std::fs::File::open(path).with_context(|| format!("lettura di {}", path.display()))?;
    let mut out = Vec::new();
    for (i, line) in BufReader::new(f).lines().enumerate() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let e: Example = serde_json::from_str(&line).with_context(|| format!("{} riga {}", path.display(), i + 1))?;
        anyhow::ensure!((0.0..=5.0).contains(&e.score), "{} riga {}: punteggio fuori da 0-5", path.display(), i + 1);
        out.push(e);
    }
    anyhow::ensure!(!out.is_empty(), "{}: nessun esempio", path.display());
    Ok(out)
}

/// Il brano di un esempio, come quello di una pagina importata da Common Crawl.
fn passage_of(text: &str) -> String {
    let mut lines = text.lines();
    let title: String = lines.next().unwrap_or("").chars().take(200).collect();
    crate::semantic::passage(&title, &lines.collect::<Vec<_>>().join("\n"))
}

fn fnv(h: u64, bytes: &[u8]) -> u64 {
    bytes.iter().fold(h, |h, b| (h ^ *b as u64).wrapping_mul(0x100000001b3))
}

/// Vettori degli esempi, dal file .vettori se corrisponde agli stessi testi.
fn embed_all(data: &Path, ex: &[Example], cache: &Path) -> Result<Vec<Vec<f32>>> {
    let tokens = crate::config::current().semantic.passage_tokens;
    let key = ex.iter().fold(fnv(0xcbf29ce484222325, &(tokens as u64).to_le_bytes()), |h, e| fnv(h, e.text.as_bytes()));
    if let Ok(mut f) = std::fs::File::open(cache) {
        let mut head = [0u8; 16];
        if f.read_exact(&mut head).is_ok() && u64::from_le_bytes(head[..8].try_into()?) == key {
            let mut buf = Vec::new();
            f.read_to_end(&mut buf)?;
            if buf.len() == ex.len() * DIM * 4 {
                info!("vettori degli esempi da {}", cache.display());
                return Ok(buf.chunks_exact(DIM * 4).map(|c| c.chunks_exact(4).map(|b| f32::from_le_bytes(b.try_into().unwrap())).collect()).collect());
            }
        }
    }
    let cfg = crate::config::current();
    let (model, batch) = crate::semantic::load_embedder(data, tokens, cfg.semantic.batch, "vettori degli esempi")?;
    let start = Instant::now();
    let mut out = Vec::with_capacity(ex.len());
    for chunk in ex.chunks(batch) {
        let texts: Vec<String> = chunk.iter().map(|e| passage_of(&e.text)).collect();
        out.extend(model.embed(&texts)?);
        if out.len() % (batch * 20) < chunk.len() || out.len() == ex.len() {
            let rate = out.len() as f64 / start.elapsed().as_secs_f64().max(0.1);
            info!("vettori degli esempi: {}/{} ({rate:.1} al secondo)", out.len(), ex.len());
        }
    }
    let mut w = BufWriter::new(std::fs::File::create(cache)?);
    w.write_all(&key.to_le_bytes())?;
    w.write_all(&(ex.len() as u64).to_le_bytes())?;
    for v in &out {
        for x in v {
            w.write_all(&x.to_le_bytes())?;
        }
    }
    w.flush()?;
    Ok(out)
}

/// Regressione ridge con termine noto: pesi = (XᵀX + λI)⁻¹ Xᵀy sui dati centrati.
pub fn fit(xs: &[&[f32]], ys: &[f32], lambda: f64) -> Result<Head> {
    let n = xs.len() as f64;
    anyhow::ensure!(n >= 2.0, "servono almeno due esempi");
    let mut mean = vec![0f64; DIM];
    for x in xs {
        for (m, v) in mean.iter_mut().zip(x.iter()) {
            *m += *v as f64 / n;
        }
    }
    let ym = ys.iter().map(|y| *y as f64).sum::<f64>() / n;
    let mut a = vec![0f64; DIM * DIM];
    let mut b = vec![0f64; DIM];
    let mut c = vec![0f64; DIM];
    for (x, y) in xs.iter().zip(ys) {
        for (ci, (v, m)) in c.iter_mut().zip(x.iter().zip(&mean)) {
            *ci = *v as f64 - m;
        }
        let dy = *y as f64 - ym;
        for i in 0..DIM {
            b[i] += c[i] * dy;
            let row = &mut a[i * DIM..i * DIM + i + 1];
            for (j, r) in row.iter_mut().enumerate() {
                *r += c[i] * c[j];
            }
        }
    }
    for i in 0..DIM {
        a[i * DIM + i] += lambda;
    }
    let w = cholesky_solve(&mut a, &b).context("sistema non risolvibile: troppi pochi esempi?")?;
    let bias = ym - w.iter().zip(&mean).map(|(w, m)| w * m).sum::<f64>();
    Ok(Head { about: String::new(), bias: bias as f32, weights: w.iter().map(|x| *x as f32).collect() })
}

/// Risolve A x = b con A simmetrica definita positiva (si usa il triangolo inferiore).
fn cholesky_solve(a: &mut [f64], b: &[f64]) -> Option<Vec<f64>> {
    let n = b.len();
    for j in 0..n {
        let mut d = a[j * n + j];
        for k in 0..j {
            d -= a[j * n + k] * a[j * n + k];
        }
        if d <= 0.0 {
            return None;
        }
        let d = d.sqrt();
        a[j * n + j] = d;
        for i in j + 1..n {
            let mut s = a[i * n + j];
            for k in 0..j {
                s -= a[i * n + k] * a[j * n + k];
            }
            a[i * n + j] = s / d;
        }
    }
    let mut y = vec![0f64; n];
    for i in 0..n {
        let s: f64 = (0..i).map(|k| a[i * n + k] * y[k]).sum();
        y[i] = (b[i] - s) / a[i * n + i];
    }
    let mut x = vec![0f64; n];
    for i in (0..n).rev() {
        let s: f64 = (i + 1..n).map(|k| a[k * n + i] * x[k]).sum();
        x[i] = (y[i] - s) / a[i * n + i];
    }
    Some(x)
}

fn pearson(a: &[f32], b: &[f32]) -> f64 {
    let n = a.len() as f64;
    let (ma, mb) = (a.iter().map(|x| *x as f64).sum::<f64>() / n, b.iter().map(|x| *x as f64).sum::<f64>() / n);
    let (mut sab, mut saa, mut sbb) = (0.0, 0.0, 0.0);
    for (x, y) in a.iter().zip(b) {
        let (dx, dy) = (*x as f64 - ma, *y as f64 - mb);
        sab += dx * dy;
        saa += dx * dx;
        sbb += dy * dy;
    }
    if saa == 0.0 || sbb == 0.0 { 0.0 } else { sab / (saa * sbb).sqrt() }
}

/// Posizioni medie (i pari merito prendono la media delle loro posizioni).
fn ranks(v: &[f32]) -> Vec<f32> {
    let mut idx: Vec<usize> = (0..v.len()).collect();
    idx.sort_by(|a, b| v[*a].total_cmp(&v[*b]));
    let mut r = vec![0f32; v.len()];
    let mut i = 0;
    while i < idx.len() {
        let mut j = i;
        while j + 1 < idx.len() && v[idx[j + 1]] == v[idx[i]] {
            j += 1;
        }
        for k in i..=j {
            r[idx[k]] = (i + j) as f32 / 2.0;
        }
        i = j + 1;
    }
    r
}

pub fn spearman(a: &[f32], b: &[f32]) -> f64 {
    pearson(&ranks(a), &ranks(b))
}

/// Misure di una serie di previsioni: Spearman, Pearson, errore medio assoluto, medie.
pub struct Metrics {
    pub n: usize,
    pub spearman: f64,
    pub pearson: f64,
    pub mae: f64,
    pub mean_pred: f64,
    pub mean_true: f64,
}

impl Metrics {
    pub fn of(pred: &[f32], truth: &[f32]) -> Self {
        let n = pred.len().max(1) as f64;
        Metrics {
            n: pred.len(),
            spearman: spearman(pred, truth),
            pearson: pearson(pred, truth),
            mae: pred.iter().zip(truth).map(|(p, t)| (p.clamp(0.0, 5.0) - t).abs() as f64).sum::<f64>() / n,
            mean_pred: pred.iter().map(|p| p.clamp(0.0, 5.0) as f64).sum::<f64>() / n,
            mean_true: truth.iter().map(|t| *t as f64).sum::<f64>() / n,
        }
    }

    fn line(&self, name: &str) -> String {
        format!(
            "{name:>8}: {:>5} esempi, Spearman {:.3}, Pearson {:.3}, errore medio {:.2}, media prevista {:.2} (vera {:.2})",
            self.n, self.spearman, self.pearson, self.mae, self.mean_pred, self.mean_true
        )
    }
}

/// Misure lingua per lingua (le lingue con meno di `min` esempi insieme, come «altre»), più il totale.
fn report(title: &str, head: &Head, ex: &[&Example], vecs: &[&Vec<f32>], min: usize) {
    let mut by: BTreeMap<String, (Vec<f32>, Vec<f32>)> = BTreeMap::new();
    let count = |l: &str| ex.iter().filter(|e| e.lang == l).count();
    let (mut all_p, mut all_t) = (Vec::new(), Vec::new());
    for (e, v) in ex.iter().zip(vecs) {
        let p = head.raw(v);
        let lang = if count(&e.lang) >= min { e.lang.clone() } else { "altre".to_string() };
        let slot = by.entry(lang).or_default();
        slot.0.push(p);
        slot.1.push(e.score);
        all_p.push(p);
        all_t.push(e.score);
    }
    info!("{title}");
    for (lang, (p, t)) in &by {
        info!("{}", Metrics::of(p, t).line(lang));
    }
    info!("{}", Metrics::of(&all_p, &all_t).line("tutte"));
}

/// Addestra la testa su `input`, la misura e la scrive in `out`.
pub fn train(data: &Path, input: &Path, test: Option<&Path>, out: &Path) -> Result<()> {
    anyhow::ensure!(crate::semantic::download::is_present(data), "modello semantico assente: lancia prima `scandaglio modello`");
    let ex = read_examples(input)?;
    let cache = |p: &Path| PathBuf::from(format!("{}.vettori", p.display()));
    let vecs = embed_all(data, &ex, &cache(input))?;
    // Un esempio su dieci (scelto dal testo, sempre lo stesso) resta fuori.
    let held = |e: &Example| fnv(0xcbf29ce484222325, e.text.as_bytes()) % 10 == 0;
    let (mut tr_x, mut tr_y, mut ho_x, mut ho_e) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (e, v) in ex.iter().zip(&vecs) {
        if held(e) {
            ho_x.push(v);
            ho_e.push(e);
        } else {
            tr_x.push(v.as_slice());
            tr_y.push(e.score);
        }
    }
    let ho_y: Vec<f32> = ho_e.iter().map(|e| e.score).collect();
    let mut best: Option<(f64, f64)> = None;
    for lambda in LAMBDAS {
        let h = fit(&tr_x, &tr_y, lambda)?;
        let pred: Vec<f32> = ho_x.iter().map(|v| h.raw(v)).collect();
        let m = Metrics::of(&pred, &ho_y);
        info!("λ = {lambda}: errore medio {:.3}, Spearman {:.3}", m.mae, m.spearman);
        if best.is_none_or(|(_, mae)| m.mae < mae) {
            best = Some((lambda, m.mae));
        }
    }
    let (lambda, _) = best.context("nessuna regolarizzazione provata")?;
    let check = fit(&tr_x, &tr_y, lambda)?;
    report(&format!("esempi tenuti fuori (λ = {lambda})"), &check, &ho_e, &ho_x, 30);
    // La testa finale usa tutti gli esempi.
    let all_x: Vec<&[f32]> = vecs.iter().map(|v| v.as_slice()).collect();
    let all_y: Vec<f32> = ex.iter().map(|e| e.score).collect();
    let mut head = fit(&all_x, &all_y, lambda)?;
    head.about = format!(
        "Regressione ridge (λ = {lambda}) sui vettori multilingual-e5-small ({} token) di {} esempi di {}. Punteggio 0-5: 0 problematico, 1 nessun valore, 2 minimo, 3 di base, 4 buono, 5 eccellente.",
        crate::config::current().semantic.passage_tokens,
        ex.len(),
        input.file_name().map(|f| f.to_string_lossy().into_owned()).unwrap_or_default()
    );
    if let Some(t) = test {
        let tex = read_examples(t)?;
        let tv = embed_all(data, &tex, &cache(t))?;
        let refs: Vec<&Example> = tex.iter().collect();
        report(&format!("insieme di prova {}", t.display()), &head, &refs, &tv.iter().collect::<Vec<_>>(), 1);
    }
    std::fs::write(out, serde_json::to_string(&head)? + "\n")?;
    info!("testa scritta in {}", out.display());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ridge_ritrova_una_retta() {
        // y = 2 + 3·x0 - x1, con vettori piccoli e diversi.
        let mut xs = Vec::new();
        let mut ys = Vec::new();
        for i in 0..400 {
            let mut v = vec![0f32; DIM];
            v[0] = ((i * 7) % 13) as f32 / 13.0;
            v[1] = ((i * 5) % 11) as f32 / 11.0;
            v[2 + i % (DIM - 2)] = 0.01;
            ys.push(2.0 + 3.0 * v[0] - v[1]);
            xs.push(v);
        }
        let refs: Vec<&[f32]> = xs.iter().map(|v| v.as_slice()).collect();
        let h = fit(&refs, &ys, 1e-4).unwrap();
        assert!((h.weights[0] - 3.0).abs() < 0.05 && (h.weights[1] + 1.0).abs() < 0.05, "{} {}", h.weights[0], h.weights[1]);
        assert!((h.raw(&xs[3]) - ys[3]).abs() < 0.02);
    }

    #[test]
    fn misure() {
        assert!((spearman(&[1.0, 2.0, 3.0], &[10.0, 20.0, 35.0]) - 1.0).abs() < 1e-9);
        assert!((spearman(&[1.0, 2.0, 3.0], &[3.0, 2.0, 1.0]) + 1.0).abs() < 1e-9);
        assert_eq!(ranks(&[5.0, 1.0, 5.0]), vec![1.5, 0.0, 1.5]);
        let m = Metrics::of(&[1.0, 2.0], &[1.5, 2.5]);
        assert!((m.mae - 0.5).abs() < 1e-9);
        assert_eq!(passage_of("Titolo\nriga uno\nriga due"), crate::semantic::passage("Titolo", "riga uno\nriga due"));
    }
}
