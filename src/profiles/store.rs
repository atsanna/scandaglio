// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! The profiles file (data/profili.toml): read by the public server (which
//! reloads it when it changes) and written by the administration. If it is
//! missing, the example profiles embedded in the executable apply.

use super::{rules, Profile};
use crate::config::Config;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

pub const FILE: &str = "profili.toml";
/// The example profiles, embedded in the executable.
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

/// The profiles in a text, checked against the configuration `cfg`.
pub fn parse(text: &str, cfg: &Config) -> Result<Vec<Profile>> {
    let mut raw: RawFile = toml::from_str(text)?;
    rules::check_all(&mut raw.profile, cfg)?;
    Ok(raw.profile)
}

/// The profiles in the data folder, or the example ones if the file is missing.
pub fn load(data: &Path) -> Result<Vec<Profile>> {
    let cfg = crate::config::current();
    let p = path(data);
    match std::fs::read_to_string(&p) {
        Ok(text) => parse(&text, &cfg).with_context(|| format!("error in {}", p.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => parse(SEED, &cfg).context("invalid example profiles"),
        Err(e) => Err(e).with_context(|| format!("reading {}", p.display())),
    }
}

const HEADER: &str = "# Scandaglio ranking profiles (Profiles page of the administration).
# The format is explained in the README (Ranking profiles) and in the
# project's profili.toml file. Saving from the administration rewrites the
# file: comments are not kept.

";

/// The file text for these profiles.
pub fn to_toml(list: &[Profile]) -> Result<String> {
    let raw = RawFile { profile: list.to_vec() };
    Ok(format!("{HEADER}{}", toml::to_string(&raw)?))
}

/// Writes all the profiles, after checking them (temporary file, then rename).
pub fn save(data: &Path, list: &[Profile]) -> Result<()> {
    let mut list = list.to_vec();
    rules::check_all(&mut list, &crate::config::current())?;
    let text = to_toml(&list)?;
    std::fs::create_dir_all(data)?;
    let p = path(data);
    let tmp = p.with_extension("toml.tmp");
    std::fs::write(&tmp, text).with_context(|| format!("writing {}", tmp.display()))?;
    std::fs::rename(&tmp, &p).with_context(|| format!("writing {}", p.display()))
}

/// Adds or replaces a profile; `old_key` is the previous key (if it changes).
pub fn upsert(data: &Path, mut p: Profile, old_key: Option<&str>) -> Result<()> {
    rules::check(&mut p, &crate::config::current())?;
    let mut list = load(data)?;
    let old = old_key.map(str::trim).filter(|k| !k.is_empty()).unwrap_or(&p.key).to_string();
    anyhow::ensure!(old == p.key || !list.iter().any(|x| x.key == p.key), "a profile with the key \"{}\" already exists", p.key);
    match list.iter_mut().find(|x| x.key == old) {
        Some(slot) => *slot = p,
        None => list.push(p),
    }
    save(data, &list)
}

/// The profile with this key.
pub fn find(data: &Path, key: &str) -> Result<Profile> {
    load(data)?.into_iter().find(|p| p.key == key).with_context(|| format!("profile \"{key}\" not found in {}", path(data).display()))
}

pub fn delete(data: &Path, key: &str) -> Result<()> {
    let mut list = load(data)?;
    let before = list.len();
    list.retain(|x| x.key != key);
    anyhow::ensure!(list.len() < before, "profile \"{key}\" not found");
    save(data, &list)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn example_profiles() {
        let list = parse(SEED, &Config::default()).unwrap();
        let keys: Vec<&str> = list.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(keys, vec!["notizie", "blog", "documentazione", "educativi", "senza-commercio"]);
        for p in &list {
            // Name and description in all the interface languages.
            for (code, _) in crate::i18n::available() {
                if code != crate::i18n::BASE {
                    assert!(p.names.contains_key(code) && p.descriptions.contains_key(code), "{}: language {code} missing", p.key);
                }
            }
            super::super::Active::new(std::sync::Arc::new(p.clone()), &Config::default()).unwrap();
        }
    }

    #[test]
    fn write_and_reread() {
        let dir = std::env::temp_dir().join(format!("scandaglio-profili-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        // Without a file: the example ones.
        assert_eq!(load(&dir).unwrap().len(), 5);
        let p = Profile { key: "solo-pdf".into(), name: "Solo PDF".into(), filetypes: vec!["pdf".into()], ..Default::default() };
        upsert(&dir, p.clone(), None).unwrap();
        assert_eq!(load(&dir).unwrap().len(), 6);
        assert!(upsert(&dir, Profile { key: "blog".into(), ..p.clone() }, Some("solo-pdf")).is_err(), "key already in use");
        upsert(&dir, Profile { key: "pdf".into(), ..p.clone() }, Some("solo-pdf")).unwrap();
        let list = load(&dir).unwrap();
        assert!(list.iter().any(|x| x.key == "pdf") && !list.iter().any(|x| x.key == "solo-pdf"));
        delete(&dir, "pdf").unwrap();
        assert!(delete(&dir, "pdf").is_err());
        // The rewritten file reads back identical.
        let again = load(&dir).unwrap();
        assert_eq!(again, parse(SEED, &Config::default()).unwrap());
        // All deleted: an empty file remains, the example ones do not come back.
        for k in again.iter().map(|p| p.key.clone()) {
            delete(&dir, &k).unwrap();
        }
        assert!(load(&dir).unwrap().is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
