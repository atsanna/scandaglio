// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Esecuzioni salvate in data/valutazione/AAAAMMGG-HHMMSS.json: data, configurazioni
//! confrontate, misure di ogni ricerca e medie. L'amministrazione le legge per
//! la cronologia e per i confronti.

use super::metrics::Scores;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const DIR: &str = "valutazione";

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Run {
    /// Inizio (secondi Unix).
    pub started: i64,
    pub seconds: f64,
    /// Pagine nell'indice al momento della prova.
    pub docs: u64,
    pub variants: Vec<VariantRun>,
    /// Risultati attesi che non sono nell'indice: (ricerca, risultato atteso).
    #[serde(default)]
    pub missing: Vec<(String, String)>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct VariantRun {
    pub name: String,
    /// Valori cambiati rispetto alla configurazione in uso ("rerank.enabled=true …").
    pub overrides: String,
    pub semantic: bool,
    pub rerank: bool,
    pub rerank_weight: f32,
    /// Media sulle ricerche con risultati attesi.
    pub avg: Scores,
    /// Ricerche con risultati attesi (quelle delle medie).
    pub judged: usize,
    /// Ricerche riordinate davvero dal reranker.
    pub reranked: usize,
    /// Tempo medio di una ricerca, in millisecondi.
    pub ms: f64,
    pub queries: Vec<QueryRun>,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct QueryRun {
    pub id: String,
    pub text: String,
    pub lang: String,
    pub kind: String,
    /// None: nessun risultato atteso.
    pub scores: Option<Scores>,
    pub reranked: bool,
    pub ms: f64,
    /// Primi risultati con il voto preso (0 = non atteso).
    pub hits: Vec<(String, u8)>,
}

pub fn dir(data: &Path) -> PathBuf {
    data.join(DIR)
}

/// Nome del file di un'esecuzione (dall'ora locale d'inizio).
pub fn file_name(started: i64) -> String {
    let t = chrono::DateTime::from_timestamp(started, 0).unwrap_or_default().with_timezone(&chrono::Local);
    format!("{}.json", t.format("%Y%m%d-%H%M%S"))
}

/// Salva l'esecuzione e cancella le più vecchie oltre `keep`; restituisce il percorso.
pub fn save(data: &Path, run: &Run, keep: usize) -> Result<PathBuf> {
    let d = dir(data);
    std::fs::create_dir_all(&d)?;
    let p = d.join(file_name(run.started));
    let tmp = p.with_extension("json.tmp");
    std::fs::write(&tmp, serde_json::to_vec(run)?)?;
    std::fs::rename(&tmp, &p).with_context(|| format!("scrittura di {}", p.display()))?;
    for old in list(data).into_iter().skip(keep.max(1)) {
        let _ = std::fs::remove_file(d.join(old));
    }
    Ok(p)
}

/// I file delle esecuzioni, dalla più recente.
pub fn list(data: &Path) -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(dir(data))
        .map(|it| it.flatten().filter_map(|e| e.file_name().into_string().ok()).filter(|n| is_run_name(n)).collect())
        .unwrap_or_default();
    v.sort_by(|a, b| b.cmp(a));
    v
}

/// "20261206-103000.json": solo cifre e trattino (niente percorsi da fuori).
pub fn is_run_name(n: &str) -> bool {
    n.strip_suffix(".json").is_some_and(|s| s.len() == 15 && s.chars().enumerate().all(|(i, c)| if i == 8 { c == '-' } else { c.is_ascii_digit() }))
}

pub fn load(data: &Path, name: &str) -> Result<Run> {
    anyhow::ensure!(is_run_name(name), "nome di esecuzione non valido");
    let p = dir(data).join(name);
    let bytes = std::fs::read(&p).with_context(|| format!("lettura di {}", p.display()))?;
    Ok(serde_json::from_slice(&bytes)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nomi_dei_file() {
        assert!(is_run_name("20261206-103000.json"));
        assert!(!is_run_name("../x.json"));
        assert!(!is_run_name("20261206_103000.json"));
        assert!(!is_run_name("20261206-103000.json.tmp"));
    }

    #[test]
    fn salva_e_sfoltisce() {
        let data = std::env::temp_dir().join(format!("scandaglio-esecuzioni-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&data);
        let run = |t: i64| Run { started: t, seconds: 1.0, docs: 5, variants: vec![], missing: vec![("it:a".into(), "host a.it".into())] };
        for t in [1_800_000_000, 1_800_000_100, 1_800_000_200] {
            save(&data, &run(t), 2).unwrap();
        }
        let names = list(&data);
        assert_eq!(names.len(), 2);
        assert_eq!(names[0], file_name(1_800_000_200));
        let back = load(&data, &names[1]).unwrap();
        assert_eq!(back.started, 1_800_000_100);
        assert_eq!(back.missing.len(), 1);
        assert!(load(&data, "../segreto.json").is_err());
        std::fs::remove_dir_all(&data).unwrap();
    }
}
