// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Modifica di `scandaglio.toml` da un modulo (pagina Configurazione
//! dell'amministrazione). Le opzioni, il loro ordine e la loro spiegazione
//! vengono dal file di esempio: ogni opzione nuova compare da sola nel modulo.
//! Il file dell'utente si modifica senza perdere commenti e formattazione, e
//! solo nei valori cambiati.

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
    /// Chiavi e segreti: il valore non si mostra mai; un campo vuoto lascia quello salvato.
    Secret,
}

/// Le opzioni segrete, riconosciute dal nome.
fn is_secret(key: &str) -> bool {
    key == "api_key" || key.ends_with("_secret") || key.ends_with("_password")
}

pub struct Field {
    /// Nome nel modulo: "sezione.chiave", o "chiave" per quelle in cima al file.
    pub name: String,
    pub key: String,
    pub help: String,
    pub kind: Kind,
    /// Valore in uso (dal file, o il predefinito), come testo; le liste una voce per riga.
    pub value: String,
    pub default: String,
    /// Per i segreti: se un valore è salvato (il valore stesso non si mostra).
    pub secret_set: bool,
    /// Commento del file di esempio così com'è, da copiare quando l'opzione entra nel file.
    raw_comment: String,
}

pub struct Section {
    /// "" per le opzioni in cima al file.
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

/// Commento sopra una chiave, senza i #; solo l'ultimo paragrafo (quello della chiave).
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

/// Le opzioni da mostrare, con i valori del file `user_text`.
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

/// Valore tipizzato da un campo del modulo.
fn parse_field(kind: Kind, name: &str, s: &str) -> Result<Value> {
    let s = s.trim();
    Ok(match kind {
        Kind::Bool => match s {
            "true" | "1" | "on" => true.into(),
            "false" | "0" | "off" | "" => false.into(),
            _ => bail!("{name}: atteso sì o no"),
        },
        Kind::Int => s.parse::<i64>().map_err(|_| anyhow!("{name}: numero intero non valido: «{s}»"))?.into(),
        Kind::Float => s.replace(',', ".").parse::<f64>().map_err(|_| anyhow!("{name}: numero non valido: «{s}»"))?.into(),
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

/// Il file `user_text` con i valori del modulo; controllato prima di restituirlo.
/// Cambia solo i valori diversi da quelli in uso.
pub fn apply(user_text: &str, form: &HashMap<String, String>) -> Result<String> {
    let mut user: DocumentMut = user_text.parse().map_err(|e| anyhow!("{e}"))?;
    // Una chiave incollata nel campo del nome della variabile va nel campo della chiave.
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
                user[&section.name].as_table_mut().ok_or_else(|| anyhow!("[{}] non è una sezione", section.name))?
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

/// Scrive il file di configurazione in modo atomico, leggibile solo dal proprietario
/// (può contenere chiavi).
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
    fn modulo_dal_file_di_esempio() {
        let s = describe("").unwrap();
        let crawl = s.iter().find(|x| x.name == "crawl").unwrap();
        let mp = crawl.fields.iter().find(|f| f.key == "max_pages").unwrap();
        assert_eq!(mp.kind, Kind::Int);
        assert!(mp.help.contains("Total pages to archive"));
        assert!(s.iter().any(|x| x.name.is_empty() && x.fields.iter().any(|f| f.key == "data")));
    }

    #[test]
    fn modifica_senza_perdere_i_commenti() {
        let user = "# mio commento\n[crawl]\nmax_pages = 500 # basta così\n";
        let form = HashMap::from([
            ("crawl.max_pages".to_string(), "500".to_string()),
            ("crawl.delay_ms".to_string(), "2000".to_string()),
            ("crawl.favor_langs".to_string(), "it\nfr\n".to_string()),
            ("search.weight_title".to_string(), "4,5".to_string()),
        ]);
        let out = apply(user, &form).unwrap();
        assert!(out.contains("# mio commento") && out.contains("max_pages = 500 # basta così"));
        assert!(out.contains("# Minimum pause between two requests"), "{out}");
        let cfg = super::super::parse(&out).unwrap();
        assert_eq!(cfg.crawl.delay_ms, 2000);
        assert_eq!(cfg.crawl.favor_langs, vec!["it", "fr"]);
        assert_eq!(cfg.search.weight_title, 4.5);
        assert!(apply(user, &HashMap::from([("crawl.delay_ms".to_string(), "10".to_string())])).is_err());
        // Chiave nel campo sbagliato: finisce in ai.api_key e non si mostra.
        let k = "not-a-real-key-for-tests";
        let out = apply("", &HashMap::from([("ai.api_key_env".to_string(), k.to_string())])).unwrap();
        let cfg = super::super::parse(&out).unwrap();
        assert_eq!((cfg.ai.api_key.as_str(), cfg.ai.api_key_env.as_str()), (k, "ANTHROPIC_API_KEY"));
        let f = describe(&out).unwrap().into_iter().flat_map(|s| s.fields).find(|f| f.name == "ai.api_key").unwrap();
        assert!(f.kind == Kind::Secret && f.secret_set && f.value.is_empty());
        // Campo vuoto: la chiave salvata resta.
        let again = apply(&out, &HashMap::from([("ai.api_key".to_string(), String::new())])).unwrap();
        assert_eq!(super::super::parse(&again).unwrap().ai.api_key, k);
        assert!(apply(user, &HashMap::from([("crawl.max_pages".to_string(), "molte".to_string())])).is_err());
    }
}
