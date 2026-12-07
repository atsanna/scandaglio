// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Il file dei profili (data/profili.toml): letto dal server pubblico (che lo
//! ricarica quando cambia) e scritto dall'amministrazione. Se manca valgono i
//! profili di esempio inclusi nell'eseguibile.

use super::{rules, Profile};
use crate::config::Config;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const FILE: &str = "profili.toml";
/// I profili di esempio, inclusi nell'eseguibile.
pub const SEED: &str = include_str!("../../profili.toml");

#[derive(Deserialize, Serialize, Default)]
#[serde(deny_unknown_fields)]
struct RawFile {
    #[serde(default)]
    profile: Vec<Profile>,
}

pub fn path(data: &Path) -> PathBuf {
    data.join(FILE)
}

/// I profili di un testo, controllati sulla configurazione `cfg`.
pub fn parse(text: &str, cfg: &Config) -> Result<Vec<Profile>> {
    let mut raw: RawFile = toml::from_str(text)?;
    rules::check_all(&mut raw.profile, cfg)?;
    Ok(raw.profile)
}

/// I profili della cartella dei dati, o quelli di esempio se il file manca.
pub fn load(data: &Path) -> Result<Vec<Profile>> {
    let cfg = crate::config::current();
    let p = path(data);
    match std::fs::read_to_string(&p) {
        Ok(text) => parse(&text, &cfg).with_context(|| format!("errore in {}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => parse(SEED, &cfg).context("profili di esempio non validi"),
        Err(e) => Err(e).with_context(|| format!("lettura di {}", p.display())),
    }
}

const HEADER: &str = "# Profili di ordinamento di Scandaglio (pagina Profili dell'amministrazione).
# Il formato è spiegato nel README (Profili di ordinamento) e nel file
# profili.toml del progetto. Salvando dall'amministrazione il file si riscrive:
# i commenti non restano.

";

/// Il testo del file per questi profili.
pub fn to_toml(list: &[Profile]) -> Result<String> {
    let raw = RawFile { profile: list.to_vec() };
    Ok(format!("{HEADER}{}", toml::to_string(&raw)?))
}

/// Scrive tutti i profili, controllati (file temporaneo e poi rinomina).
pub fn save(data: &Path, list: &[Profile]) -> Result<()> {
    let mut list = list.to_vec();
    rules::check_all(&mut list, &crate::config::current())?;
    let text = to_toml(&list)?;
    std::fs::create_dir_all(data)?;
    let p = path(data);
    let tmp = p.with_extension("toml.tmp");
    std::fs::write(&tmp, text).with_context(|| format!("scrittura di {}", tmp.display()))?;
    std::fs::rename(&tmp, &p).with_context(|| format!("scrittura di {}", p.display()))
}

/// Aggiunge o sostituisce un profilo; `old_key` è la chiave di prima (se cambia).
pub fn upsert(data: &Path, mut p: Profile, old_key: Option<&str>) -> Result<()> {
    rules::check(&mut p, &crate::config::current())?;
    let mut list = load(data)?;
    let old = old_key.map(str::trim).filter(|k| !k.is_empty()).unwrap_or(&p.key).to_string();
    anyhow::ensure!(old == p.key || !list.iter().any(|x| x.key == p.key), "c'è già un profilo con la chiave «{}»", p.key);
    match list.iter_mut().find(|x| x.key == old) {
        Some(slot) => *slot = p,
        None => list.push(p),
    }
    save(data, &list)
}

/// Il profilo con questa chiave.
pub fn find(data: &Path, key: &str) -> Result<Profile> {
    load(data)?.into_iter().find(|p| p.key == key).with_context(|| format!("profilo «{key}» non trovato in {}", path(data).display()))
}

pub fn delete(data: &Path, key: &str) -> Result<()> {
    let mut list = load(data)?;
    let before = list.len();
    list.retain(|x| x.key != key);
    anyhow::ensure!(list.len() < before, "profilo «{key}» non trovato");
    save(data, &list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profili_di_esempio() {
        let list = parse(SEED, &Config::default()).unwrap();
        let keys: Vec<&str> = list.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, vec!["notizie", "blog", "documentazione", "educativi", "senza-commercio"]);
        for p in &list {
            // Nome e spiegazione in tutte le lingue delle interfacce.
            for (code, _) in crate::i18n::available() {
                if code != crate::i18n::BASE {
                    assert!(p.names.contains_key(code) && p.descriptions.contains_key(code), "{}: manca la lingua {code}", p.key);
                }
            }
            super::super::Active::new(std::sync::Arc::new(p.clone()), &Config::default()).unwrap();
        }
    }

    #[test]
    fn scrittura_e_rilettura() {
        let dir = std::env::temp_dir().join(format!("scandaglio-profili-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // Senza file: quelli di esempio.
        assert_eq!(load(&dir).unwrap().len(), 5);
        let p = Profile { key: "solo-pdf".into(), name: "Solo PDF".into(), filetypes: vec!["pdf".into()], ..Default::default() };
        upsert(&dir, p.clone(), None).unwrap();
        assert_eq!(load(&dir).unwrap().len(), 6);
        assert!(upsert(&dir, Profile { key: "blog".into(), ..p.clone() }, Some("solo-pdf")).is_err(), "chiave già usata");
        upsert(&dir, Profile { key: "pdf".into(), ..p.clone() }, Some("solo-pdf")).unwrap();
        let list = load(&dir).unwrap();
        assert!(list.iter().any(|x| x.key == "pdf") && !list.iter().any(|x| x.key == "solo-pdf"));
        delete(&dir, "pdf").unwrap();
        assert!(delete(&dir, "pdf").is_err());
        // Il file riscritto si rilegge uguale.
        let again = load(&dir).unwrap();
        assert_eq!(again, parse(SEED, &Config::default()).unwrap());
        // Tutti cancellati: resta un file vuoto, non tornano quelli di esempio.
        for k in again.iter().map(|p| p.key.clone()) {
            delete(&dir, &k).unwrap();
        }
        assert!(load(&dir).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
