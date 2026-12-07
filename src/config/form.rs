// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Editing `scandaglio.toml` from a form (Configuration page of the
//! administration). The options, their order and their explanation come from
//! the example file: every new option shows up in the form by itself.
//! The user's file is edited without losing comments and formatting, and only
//! in the changed values.

use super::TEMPLATE;
use anyhow::{anyhow, bail, Result};
use std::collections::HashMap;
use toml_edit::{Array, Decor, DocumentMut, Item, Key, Table, Value};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Bool,
    Int,
    Float,
    Text,
    List,
    /// Keys and secrets: the value is never shown; an empty field keeps the saved one.
    Secret,
}

/// Secret options, recognized by name.
fn is_secret(key: &str) -> bool {
    key == "api_key" || key.ends_with("_secret") || key.ends_with("_password")
}

pub struct Field {
    /// Name in the form: "section.key", or "key" for those at the top of the file.
    pub name: String,
    pub key: String,
    pub help: String,
    pub kind: Kind,
    /// Value in use (from the file, or the default), as text; lists one entry per line.
    pub value: String,
    pub default: String,
    /// For secrets: whether a value is saved (the value itself is not shown).
    pub secret_set: bool,
    /// Comment from the example file as it is, to copy when the option is added to the file.
    raw_comment: String,
}

pub struct Section {
    /// "" for the options at the top of the file.
    pub name: String,
    pub fields: Vec<Field>,
}

fn kind_of(v: &Value) -> Kind {
    match v {
        Value::Boolean(_) => Kind::Bool,
        Value::Integer(_) => Kind::Int,
        Value::Float(_) => Kind::Float,
        Value::Array(_) => Kind::List,
        _ => Kind::Text,
    }
}

fn show(v: &Value) -> String {
    match v {
        Value::Boolean(b) => b.value().to_string(),
        Value::Integer(i) => i.value().to_string(),
        Value::Float(f) => f.value().to_string(),
        Value::String(s) => s.value().clone(),
        Value::Array(a) => a.iter().filter_map(|x| x.as_str()).collect::<Vec<_>>().join("\n"),
        other => other.to_string().trim().to_string(),
    }
}

/// Comment above a key, without the #; only the last paragraph (the key's own).
fn comment(prefix: Option<&str>) -> String {
    let text = prefix.unwrap_or("");
    let para = text.trim_end().rsplit("\n\n").next().unwrap_or("");
    para.lines().map(|l| l.trim().trim_start_matches('#').trim()).collect::<Vec<_>>().join(" ").trim().to_string()
}

fn sections_of(doc: &DocumentMut) -> Vec<(String, &Table)> {
    let mut out = vec![(String::new(), doc.as_table())];
    for (name, item) in doc.as_table().iter() {
        if let Some(t) = item.as_table() {
            out.push((name.to_string(), t));
        }
    }
    out
}

fn user_value<'a>(user: &'a DocumentMut, section: &str, key: &str) -> Option<&'a Value> {
    let item = if section.is_empty() { user.get(key) } else { user.get(section).and_then(|t| t.get(key)) };
    item.and_then(Item::as_value)
}

/// The options to show, with the values from the file `user_text`.
pub fn describe(user_text: &str) -> Result<Vec<Section>> {
    let tpl: DocumentMut = TEMPLATE.parse()?;
    let user: DocumentMut = user_text.parse().map_err(|e| anyhow!("{e}"))?;
    let mut out = Vec::new();
    for (name, table) in sections_of(&tpl) {
        let mut fields = Vec::new();
        for (key, item) in table.iter() {
            let Some(def) = item.as_value() else { continue };
            let raw = table.key(key).and_then(|k| k.leaf_decor().prefix()).and_then(|p| p.as_str()).unwrap_or("");
            let help = comment(Some(raw));
            let para = raw.trim_end().rsplit("\n\n").next().unwrap_or("").trim_start_matches('\n');
            let raw_comment = if para.is_empty() { String::new() } else { format!("\n{para}\n") };
            let mut value = user_value(&user, &name, key).map(show).unwrap_or_else(|| show(def));
            let field_name = if name.is_empty() { key.to_string() } else { format!("{name}.{key}") };
            let (kind, secret_set) = if is_secret(key) { (Kind::Secret, !value.trim().is_empty()) } else { (kind_of(def), false) };
            if kind == Kind::Secret {
                value.clear();
            }
            fields.push(Field { name: field_name, key: key.to_string(), help, kind, value, default: show(def), secret_set, raw_comment });
        }
        if !fields.is_empty() {
            out.push(Section { name, fields });
        }
    }
    Ok(out)
}

/// Typed value from a form field.
fn parse_field(kind: Kind, name: &str, s: &str) -> Result<Value> {
    let s = s.trim();
    Ok(match kind {
        Kind::Bool => match s {
            "true" | "1" | "on" => true.into(),
            "false" | "0" | "off" | "" => false.into(),
            _ => bail!("{name}: expected yes or no"),
        },
        Kind::Int => s.parse::<i64>().map_err(|_| anyhow!("{name}: invalid integer: '{s}'"))?.into(),
        Kind::Float => s.replace(',', ".").parse::<f64>().map_err(|_| anyhow!("{name}: invalid number: '{s}'"))?.into(),
        Kind::Text | Kind::Secret => s.into(),
        Kind::List => {
            let mut a = Array::new();
            for l in s.lines().map(str::trim).filter(|l| !l.is_empty()) {
                a.push(l);
            }
            Value::Array(a)
        }
    })
}

/// The file `user_text` with the form's values; checked before being returned.
/// Only values that differ from those in use are changed.
pub fn apply(user_text: &str, form: &HashMap<String, String>) -> Result<String> {
    let mut user: DocumentMut = user_text.parse().map_err(|e| anyhow!("{e}"))?;
    // A key pasted into the variable-name field goes into the key field.
    let mut form = form.clone();
    if let Some(env) = form.get("ai.api_key_env").map(|s| s.trim().to_string()) {
        if !env.is_empty() && !crate::ai::is_env_name(&env) {
            form.insert("ai.api_key".into(), env);
            form.insert("ai.api_key_env".into(), "ANTHROPIC_API_KEY".into());
        }
    }
    for section in describe(user_text)? {
        for f in section.fields {
            let Some(raw) = form.get(&f.name) else { continue };
            if f.kind == Kind::Secret && raw.trim().is_empty() {
                continue;
            }
            let new = parse_field(f.kind, &f.name, raw)?;
            if show(&new) == show(&parse_field(f.kind, &f.name, &f.value)?) {
                continue;
            }
            let table = if section.name.is_empty() {
                user.as_table_mut()
            } else {
                if !user.contains_key(&section.name) {
                    let mut t = Table::new();
                    t.decor_mut().set_prefix("\n");
                    user.insert(&section.name, Item::Table(t));
                }
                user[&section.name].as_table_mut().ok_or_else(|| anyhow!("[{}] is not a section", section.name))?
            };
            if table.contains_key(&f.key) {
                table.insert(&f.key, Item::Value(new));
            } else {
                let key = Key::new(f.key.as_str()).with_leaf_decor(Decor::new(f.raw_comment.as_str(), " "));
                table.insert_formatted(&key, Item::Value(new));
            }
        }
    }
    let text = user.to_string();
    super::parse(&text)?;
    Ok(text)
}

/// Writes the configuration file atomically, readable only by the owner
/// (it may contain keys).
pub fn write(path: &std::path::Path, text: &str) -> Result<()> {
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o600))?;
    }
    std::fs::rename(&tmp, path)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn form_from_example_file() {
        let s = describe("").unwrap();
        let crawl = s.iter().find(|x| x.name == "crawl").unwrap();
        let mp = crawl.fields.iter().find(|f| f.key == "max_pages").unwrap();
        assert_eq!(mp.kind, Kind::Int);
        assert!(mp.help.contains("Total pages to archive"));
        assert!(s.iter().any(|x| x.name.is_empty() && x.fields.iter().any(|f| f.key == "data")));
    }

    #[test]
    fn edit_without_losing_comments() {
        let user = "# my comment\n[crawl]\nmax_pages = 500 # that's enough\n";
        let form = HashMap::from([
            ("crawl.max_pages".to_string(), "500".to_string()),
            ("crawl.delay_ms".to_string(), "2000".to_string()),
            ("crawl.favor_langs".to_string(), "it\nfr\n".to_string()),
            ("search.weight_title".to_string(), "4,5".to_string()),
        ]);
        let out = apply(user, &form).unwrap();
        assert!(out.contains("# my comment") && out.contains("max_pages = 500 # that's enough"));
        assert!(out.contains("# Minimum pause between two requests"), "{out}");
        let cfg = super::super::parse(&out).unwrap();
        assert_eq!(cfg.crawl.delay_ms, 2000);
        assert_eq!(cfg.crawl.favor_langs, vec!["it", "fr"]);
        assert_eq!(cfg.search.weight_title, 4.5);
        assert!(apply(user, &HashMap::from([("crawl.delay_ms".to_string(), "10".to_string())])).is_err());
        // Key in the wrong field: it ends up in ai.api_key and is not shown.
        let k = "not-a-real-key-for-tests";
        let out = apply("", &HashMap::from([("ai.api_key_env".to_string(), k.to_string())])).unwrap();
        let cfg = super::super::parse(&out).unwrap();
        assert_eq!((cfg.ai.api_key.as_str(), cfg.ai.api_key_env.as_str()), (k, "ANTHROPIC_API_KEY"));
        let f = describe(&out).unwrap().into_iter().flat_map(|s| s.fields).find(|f| f.name == "ai.api_key").unwrap();
        assert!(f.kind == Kind::Secret && f.secret_set && f.value.is_empty());
        // Empty field: the saved key stays.
        let again = apply(&out, &HashMap::from([("ai.api_key".to_string(), String::new())])).unwrap();
        assert_eq!(super::super::parse(&again).unwrap().ai.api_key, k);
        assert!(apply(user, &HashMap::from([("crawl.max_pages".to_string(), "many".to_string())])).is_err());
    }
}
