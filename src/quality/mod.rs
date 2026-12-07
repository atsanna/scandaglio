// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Classificatore di qualità dei testi: ogni pagina riceve un punteggio da 0
//! a 5 sul valore del suo contenuto (0 problematico: spam, testo rotto,
//! pornografia; 1 nessun valore; 2 minimo; 3 di base; 4 buono; 5 eccellente),
//! come fa il classificatore di FineWeb-Edu, invece delle sole regole a mano.
//!
//! Il punteggio viene da una testa lineare (head.rs) applicata ai vettori
//! semantici già calcolati per la ricerca semantica (vectors.bin): nessun
//! secondo passaggio di un modello sui testi, quindi pochi secondi per un
//! milione di pagine. I punteggi stanno in data/quality.bin (file.rs), che il
//! motore carica accanto all'indice: niente ricostruzione dell'indice, e senza
//! il file la ricerca resta com'era. Si calcolano alla fine (e a ogni
//! salvataggio intermedio) di `scandaglio vettori`, oppure con `scandaglio qualita`.
//! Nell'ordinamento contano col peso `search.quality_weight` (factor), rispetto
//! alla pagina tipica della stessa lingua (quality.per_language_min): la testa
//! non dà lo stesso punteggio alla stessa pagina in lingue diverse.

pub mod file;
pub mod head;
pub mod train;

pub use file::Scores;

use anyhow::Result;
use std::path::Path;
use std::time::Instant;

/// Un calcolo dei punteggi alla volta.
pub const LOCK: &str = "qualita.lock";

/// Esito di un calcolo.
pub struct Summary {
    pub pages: usize,
    pub median: f32,
    pub secs: f64,
    pub histogram: [u64; 5],
}

impl Summary {
    pub fn describe(&self) -> String {
        let h = self.histogram.map(|n| n.to_string()).join(" / ");
        format!("{} pagine in {:.1} s, mediana {:.2}; per fascia 0-1 / 1-2 / 2-3 / 3-4 / 4-5: {h}", self.pages, self.secs, self.median)
    }
}

/// Calcola i punteggi di tutte le pagine che hanno un vettore semantico e li
/// salva in quality.bin. Rifà sempre tutto: leggere vectors.bin costa più del
/// calcolo stesso, e così una testa nuova vale per tutte le pagine.
pub fn build(data: &Path) -> Result<Summary> {
    let _lock = crate::lock::Lock::take(data, LOCK, "calcolo della qualità")?;
    let start = Instant::now();
    let head = head::Head::configured(data)?;
    let mut pairs: Vec<(u64, u8)> = Vec::new();
    let n = crate::semantic::vectors::scan(data, |id, v| pairs.push((id, file::encode(head.score(&v)))))?;
    anyhow::ensure!(n > 0, "nessun vettore semantico: lancia prima `scandaglio vettori`");
    let scores = Scores::from_pairs(pairs, head.fingerprint());
    scores.save(data)?;
    Ok(Summary { pages: scores.len(), median: scores.median, secs: start.elapsed().as_secs_f64(), histogram: scores.histogram() })
}

/// Il lavoro `scandaglio qualita`: a bassa priorità come i vettori.
pub fn run(data: &Path) -> Result<Summary> {
    let cfg = crate::config::current();
    anyhow::ensure!(cfg.quality.enabled, "classificatore di qualità spento (quality.enabled = false)");
    if cfg.semantic.low_priority {
        crate::semantic::lower_priority();
    }
    build(data)
}

/// Fattore dell'ordinamento per una pagina col punteggio `score`, rispetto
/// alla pagina tipica col punteggio `median`: ((1 + punteggio) / (1 + mediana))
/// elevato a `weight`. La pagina tipica vale 1, le migliori un po' di più, le
/// peggiori un po' di meno; le pagine senza punteggio e il peso 0 lasciano tutto com'è.
/// Il motore usa la stessa formula attraverso ratio_byte e factor_table.
#[cfg(test)]
pub fn factor(weight: f32, score: Option<f32>, median: f32) -> f32 {
    match score {
        Some(s) if weight > 0.0 => (weight * log_ratio(s, median)).exp(),
        _ => 1.0,
    }
}

/// ln((1 + punteggio) / (1 + mediana)): fra -1,8 e 1,8.
pub fn log_ratio(score: f32, median: f32) -> f32 {
    ((1.0 + score.clamp(0.0, 5.0)) / (1.0 + median.clamp(0.0, 5.0))).ln()
}

/// Passi del rapporto in un byte: da -1,8 (0) a +1,8 (252); file::NONE = nessun punteggio.
const RATIO_STEP: f32 = 70.0;
const RATIO_MIN: f32 = -1.8;

/// Il rapporto di una pagina con la sua pagina tipica, in un byte (per il motore).
pub fn ratio_byte(score: f32, median: f32) -> u8 {
    ((log_ratio(score, median) - RATIO_MIN) * RATIO_STEP).round().clamp(0.0, 252.0) as u8
}

/// Il fattore di ogni byte di rapporto col peso `weight`, per non calcolare una
/// potenza a ogni documento trovato.
pub fn factor_table(weight: f32) -> [f32; 256] {
    std::array::from_fn(|b| if b as u8 == file::NONE || weight <= 0.0 { 1.0 } else { (weight * (b as f32 / RATIO_STEP + RATIO_MIN)).exp() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fattore_dolce() {
        assert_eq!(factor(0.4, None, 1.5), 1.0);
        assert_eq!(factor(0.0, Some(5.0), 1.5), 1.0);
        assert!((factor(0.4, Some(1.5), 1.5) - 1.0).abs() < 1e-6);
        let (bad, good, best) = (factor(0.4, Some(0.0), 1.5), factor(0.4, Some(3.0), 1.5), factor(0.4, Some(5.0), 1.5));
        assert!(bad < 1.0 && 1.0 < good && good < best, "{bad} {good} {best}");
        assert!((bad - 0.693).abs() < 0.01 && (best - 1.419).abs() < 0.01, "{bad} {best}");
        // Dal byte del rapporto, lo stesso fattore (a meno dell'arrotondamento).
        let t = factor_table(0.4);
        assert_eq!(t[file::NONE as usize], 1.0);
        assert!((t[ratio_byte(3.0, 1.5) as usize] - good).abs() < 0.005);
        assert!((t[ratio_byte(1.5, 1.5) as usize] - 1.0).abs() < 0.005);
        assert_eq!(ratio_byte(5.0, 0.0), 251);
        assert_eq!(ratio_byte(0.0, 5.0), 1);
        assert!(factor_table(0.0).iter().all(|f| *f == 1.0));
    }

    #[test]
    fn calcolo_dai_vettori() {
        use crate::semantic::embed::DIM;
        use crate::semantic::vectors::{self, Vector};
        let dir = std::env::temp_dir().join(format!("scandaglio-quality-build-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(build(&dir).is_err(), "senza vettori non c'è niente da calcolare");
        let mut a = vec![0f32; DIM];
        a[0] = 1.0;
        let v = std::collections::HashMap::from([(1u64, Vector::from_f32(0, &a)), (2u64, Vector::from_f32(0, &a))]);
        vectors::save(&dir, &v).unwrap();
        let s = build(&dir).unwrap();
        assert_eq!(s.pages, 2);
        let back = Scores::load(&dir).unwrap().unwrap();
        let expect = head::Head::builtin().score(&Vector::from_f32(0, &a));
        assert!((back.get(1).unwrap() - expect).abs() <= 0.01);
        assert_eq!(back.head, head::Head::builtin().fingerprint());
        let _ = std::fs::remove_dir_all(dir);
    }
}
