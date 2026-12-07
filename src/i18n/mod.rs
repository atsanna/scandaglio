// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Multilingual interfaces: text catalogs per language, embedded in the
//! executable (src/i18n/<lang>/*.toml) and correctable or extendable with
//! lang/<lang>.toml files next to the configuration. A new language is added
//! with a new file: missing keys are taken from Italian.
//!
//! In the texts, {name} is a placeholder (`L::f`). Keys are "area.name".

mod builtin;

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The reference language: every key exists here.
pub const BASE: &str = "it";

pub struct Catalog {
    pub code: String,
    /// Name of the language in the language itself ("Italiano", "English").
    pub name: String,
    map: HashMap<String, String>,
}

struct Catalogs {
    langs: BTreeMap<String, &'static Catalog>,
}

static CATALOGS: OnceLock<Catalogs> = OnceLock::new();
static OVERRIDES: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Folder of the additional catalogs (lang/ next to the configuration); to be called at startup.
pub fn set_override_dir(dir: Option<PathBuf>) {
    let _ = OVERRIDES.set(dir);
}

/// Flattens a sectioned TOML into "section.key" keys.
fn flatten(prefix: &str, t: &toml::Table, out: &mut HashMap<String, String>) {
    for (k, v) in t {
        let key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
        match v {
            toml::Value::Table(sub) => flatten(&key, sub, out),
            toml::Value::String(s) => {
                out.insert(key, s.clone());
            }
            other => {
                out.insert(key, other.to_string());
            }
        }
    }
}

fn parse_into(text: &str, map: &mut HashMap<String, String>, origin: &str) {
    match toml::from_str::<toml::Table>(text) {
        Ok(t) => flatten("", &t, map),
        Err(e) => tracing::warn!("invalid catalog {origin}: {e}"),
    }
}

fn load() -> Catalogs {
    let mut maps: BTreeMap<String, HashMap<String, String>> = BTreeMap::new();
    for (code, text) in builtin::FILES {
        parse_into(text, maps.entry(code.to_string()).or_default(), code);
    }
    if let Some(Some(dir)) = OVERRIDES.get() {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            let Some(code) = p.file_stem().and_then(|s| s.to_str()).map(str::to_lowercase) else { continue };
            if p.extension().and_then(|x| x.to_str()) != Some("toml") || code.len() > 8 {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(&p) {
                parse_into(&text, maps.entry(code).or_default(), &p.display().to_string());
            }
        }
    }
    let langs = maps
        .into_iter()
        .map(|(code, map)| {
            let name = map.get("lang.name").cloned().unwrap_or_else(|| code.clone());
            let c: &'static Catalog = Box::leak(Box::new(Catalog { code: code.clone(), name, map }));
            (code, c)
        })
        .collect();
    Catalogs { langs }
}

fn catalogs() -> &'static Catalogs {
    CATALOGS.get_or_init(load)
}

/// An interface language.
#[derive(Clone, Copy)]
pub struct L(&'static Catalog);

impl L {
    /// The language with the given code, or the default one, or Italian.
    pub fn get(code: &str) -> L {
        let c = catalogs();
        let code = code.trim().to_lowercase();
        let base = code.split(['-', '_']).next().unwrap_or("");
        c.langs
            .get(code.as_str())
            .or_else(|| c.langs.get(base))
            .map(|x| L(x))
            .unwrap_or_else(L::default_lang)
    }

    /// Default language from the configuration (ui.lang).
    pub fn default_lang() -> L {
        let c = catalogs();
        let want = crate::config::current().ui.lang.clone();
        c.langs.get(want.as_str()).or_else(|| c.langs.get(BASE)).map(|x| L(x)).expect("Italian catalog missing")
    }

    /// Chooses between the saved preference and the browser language (Accept-Language).
    pub fn choose(pref: Option<&str>, accept_language: Option<&str>) -> L {
        let c = catalogs();
        if let Some(p) = pref.filter(|p| !p.is_empty()) {
            if c.langs.contains_key(p) {
                return L::get(p);
            }
        }
        if crate::config::current().ui.follow_browser {
            let mut wanted: Vec<(f32, String)> = accept_language
                .unwrap_or("")
                .split(',')
                .filter_map(|part| {
                    let mut it = part.trim().split(';');
                    let tag = it.next()?.trim().to_lowercase();
                    let q = it.find_map(|x| x.trim().strip_prefix("q=")).and_then(|q| q.parse().ok()).unwrap_or(1.0);
                    (!tag.is_empty() && tag != "*").then_some((q, tag))
                })
                .collect();
            wanted.sort_by(|a, b| b.0.total_cmp(&a.0));
            for (_, tag) in wanted {
                let base = tag.split('-').next().unwrap_or("");
                if c.langs.contains_key(tag.as_str()) || c.langs.contains_key(base) {
                    return L::get(&tag);
                }
            }
        }
        L::default_lang()
    }

    pub fn code(&self) -> &'static str {
        &self.0.code
    }

    pub fn name(&self) -> &'static str {
        &self.0.name
    }

    /// The text of the key; if missing in this language, the Italian one; then the key itself.
    pub fn t(&self, key: &str) -> &'static str {
        if let Some(s) = self.0.map.get(key) {
            return s;
        }
        if let Some(s) = catalogs().langs.get(BASE).and_then(|b| b.map.get(key)) {
            return s;
        }
        Box::leak(key.to_string().into_boxed_str())
    }

    /// The text with the {name} placeholders replaced.
    pub fn f(&self, key: &str, args: &[(&str, &dyn std::fmt::Display)]) -> String {
        let mut s = self.t(key).to_string();
        for (k, v) in args {
            s = s.replace(&format!("{{{k}}}"), &v.to_string());
        }
        s
    }

    /// Text that depends on a number: key.one for 1, key.other otherwise, with {n}.
    pub fn n(&self, key: &str, n: u64) -> String {
        let k = if n == 1 { format!("{key}.one") } else { format!("{key}.other") };
        self.f(&k, &[("n", &crate::web::fmt_int_l(n, *self))])
    }

    /// The text if the key exists in this language or in Italian.
    pub fn try_t(&self, key: &str) -> Option<&'static str> {
        self.0.map.get(key).or_else(|| catalogs().langs.get(BASE).and_then(|b| b.map.get(key))).map(String::as_str)
    }
}

/// The available languages: (code, name), ordered by code.
pub fn available() -> Vec<(&'static str, &'static str)> {
    catalogs().langs.values().map(|c| (c.code.as_str(), c.name.as_str())).collect()
}

/// Writes the built-in catalogs into `dir` (one per language), without overwriting.
pub fn export(dir: &Path) -> anyhow::Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let mut by_lang: BTreeMap<&str, String> = BTreeMap::new();
    for (code, text) in builtin::FILES {
        let e = by_lang.entry(code).or_default();
        e.push_str(text);
        e.push('\n');
    }
    let mut written = Vec::new();
    for (code, text) in by_lang {
        let p = dir.join(format!("{code}.toml"));
        if !p.exists() {
            std::fs::write(&p, text)?;
            written.push(p);
        }
    }
    Ok(written)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_language_has_all_keys() {
        let c = catalogs();
        let base = &c.langs[BASE].map;
        for (code, cat) in &c.langs {
            let missing: Vec<&String> = base.keys().filter(|k| !cat.map.contains_key(*k)).collect();
            assert!(missing.is_empty(), "language {code}: missing {missing:?}");
            for (k, v) in &cat.map {
                for ph in base.get(k).map(|b| placeholders(b)).unwrap_or_default() {
                    assert!(v.contains(&ph), "language {code}, key {k}: missing placeholder {ph}");
                }
            }
        }
    }

    fn placeholders(s: &str) -> Vec<String> {
        s.split('{').skip(1).filter_map(|p| p.split_once('}').map(|(n, _)| format!("{{{n}}}"))).filter(|p| p.len() < 20 && !p.contains(' ')).collect()
    }

    #[test]
    fn language_choice() {
        assert_eq!(L::choose(None, Some("fr-CH, fr;q=0.9, en;q=0.8")).code(), "fr");
        assert_eq!(L::choose(Some("de"), Some("fr")).code(), "de");
        assert_eq!(L::choose(None, Some("xx")).code(), BASE);
        assert_eq!(L::get("en").f("test.hello", &[("who", &"Ada")]), "Hello, Ada");
        assert_eq!(L::get("it").n("test.pages", 1), "1 pagina");
        assert_eq!(L::get("it").n("test.pages", 1200), "1.200 pagine");
        assert_eq!(L::get("en").n("test.pages", 1200), "1,200 pages");
    }
}
