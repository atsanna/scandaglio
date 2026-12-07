// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! Modulo di un profilo di ordinamento: campi, menu per le scelte fisse
//! (lingue, tipi di file e di pagina, età) e lettura dei valori inviati.

use super::super::choices::{render, Choices};
use super::super::layout::token_field;
use super::super::ui::lang_name;
use super::super::AdminState;
use super::{t, PATH};
use crate::i18n::L;
use crate::profiles::{overrides, rules, Profile, SiteBoost};
use crate::web::esc;
use anyhow::{bail, Result};

/// Età massime proposte, in giorni (0 = qualsiasi).
const AGES: [u32; 9] = [0, 1, 7, 30, 90, 180, 365, 730, 1825];

fn kinds(l: L) -> Vec<(String, String)> {
    rules::KINDS.iter().map(|k| (k.to_string(), t(l, &format!("kind_{k}")).to_string())).collect()
}

fn langs(l: L) -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = crate::urlnorm::LANG_CODES.iter().map(|c| (c.to_string(), format!("{} ({c})", lang_name(l, c)))).collect();
    v.sort_by(|a, b| a.1.to_lowercase().cmp(&b.1.to_lowercase()));
    v
}

/// I pesi dei siti, una riga per peso: "1.5 a.it b.it".
pub fn boosts_text(b: &[SiteBoost]) -> String {
    b.iter().map(|b| format!("{} {}", b.weight, b.sites.join(" "))).collect::<Vec<_>>().join("\n")
}

fn parse_boosts(text: &str) -> Result<Vec<SiteBoost>> {
    let mut out = Vec::new();
    for line in text.lines().map(str::trim).filter(|l| !l.is_empty()) {
        // La virgola può essere quella decimale del peso (0,5): fra i siti si toglie.
        let mut parts = line.split([' ', '\t', ';']).map(|s| s.trim_matches(',')).filter(|s| !s.is_empty());
        let w = parts.next().unwrap_or("");
        let Ok(weight) = w.replace(',', ".").parse::<f32>() else { bail!("«{line}»: atteso il peso e poi i siti, per esempio 1.5 wikipedia.org") };
        out.push(SiteBoost { weight, sites: parts.map(String::from).collect() });
    }
    Ok(out)
}

/// Il profilo descritto dal modulo (coppie nome/valore; i menu a scelta multipla ripetono il nome).
pub fn from_form(pairs: &[(String, String)]) -> Result<Profile> {
    let one = |k: &str| pairs.iter().find(|(n, _)| n == k).map(|(_, v)| v.trim().to_string()).unwrap_or_default();
    let many = |k: &str| pairs.iter().filter(|(n, v)| n == k && !v.trim().is_empty()).map(|(_, v)| v.trim().to_string()).collect::<Vec<_>>();
    let lines = |k: &str| one(k).split(['\n', ',', ' ']).map(str::trim).filter(|s| !s.is_empty()).map(String::from).collect::<Vec<_>>();
    let mut p = Profile {
        key: one("key"),
        name: one("name"),
        description: one("description"),
        sites: lines("sites"),
        exclude_sites: lines("exclude_sites"),
        langs: many("langs"),
        filetypes: many("filetypes"),
        kinds: many("kinds"),
        exclude_kinds: many("exclude_kinds"),
        max_age_days: one("max_age_days").parse().unwrap_or(0),
        paths: lines("paths"),
        exclude_paths: lines("exclude_paths"),
        boosts: parse_boosts(&one("boosts"))?,
        weights: one("weights"),
        ..Default::default()
    };
    for (code, _) in crate::i18n::available() {
        let (n, d) = (one(&format!("name_{code}")), one(&format!("desc_{code}")));
        if !n.is_empty() {
            p.names.insert(code.to_string(), n);
        }
        if !d.is_empty() {
            p.descriptions.insert(code.to_string(), d);
        }
    }
    Ok(p)
}

fn textarea(name: &str, label: &str, value: &str, rows: usize) -> String {
    format!(r#"<label for="{name}">{label}</label><textarea id="{name}" name="{name}" rows="{rows}" spellcheck="false">{}</textarea>"#, esc(value))
}

fn multi(name: &str, label: &str, chosen: &[String], list: Vec<(String, String)>) -> String {
    format!(r#"<label for="{name}">{label}</label>{}"#, render(name, &chosen.join("\n"), &Choices::Many(list)))
}

/// Il modulo, vuoto o con il profilo `p` da modificare.
pub fn card(state: &AdminState, l: L, p: Option<&Profile>) -> String {
    let empty = Profile::default();
    let v = p.unwrap_or(&empty);
    let mut ages = String::new();
    let mut age_list: Vec<u32> = AGES.to_vec();
    if !age_list.contains(&v.max_age_days) {
        age_list.push(v.max_age_days);
    }
    for d in age_list {
        let label = if d == 0 { t(l, "age_any").to_string() } else { l.f("admin.profiles.age_days", &[("n", &d)]) };
        ages.push_str(&format!(r#"<option value="{d}"{}>{}</option>"#, if d == v.max_age_days { " selected" } else { "" }, esc(&label)));
    }
    let mut tr = String::new();
    for (code, name) in crate::i18n::available() {
        if code == crate::i18n::BASE {
            continue;
        }
        let get = |m: &std::collections::BTreeMap<String, String>| m.get(code).cloned().unwrap_or_default();
        tr.push_str(&format!(
            r#"<label for="name_{code}">{} · {name}</label><input type="text" id="name_{code}" name="name_{code}" maxlength="60" value="{}"><input type="text" name="desc_{code}" aria-label="{} · {name}" value="{}">"#,
            t(l, "name"),
            esc(&get(&v.names)),
            t(l, "description"),
            esc(&get(&v.descriptions)),
        ));
    }
    let cfg = crate::config::current();
    let options: String = overrides::allowed(&cfg).into_iter().map(|(n, val)| format!(r#"<option value="{n}={}">"#, esc(&val))).collect();
    let options_list: String =
        overrides::allowed(&cfg).into_iter().map(|(n, val)| format!("<code>{}={}</code>", esc(&n), esc(&val))).collect::<Vec<_>>().join(" ");
    let (title, cancel) = match p {
        Some(_) => (t(l, "edit_title"), format!(r#" <a class="btn" href="{PATH}">{}</a>"#, t(l, "cancel"))),
        None => (t(l, "new_title"), String::new()),
    };
    let filetypes = rules::FILETYPES.iter().map(|f| (f.to_string(), f.to_string())).collect();
    format!(
        r#"<section class="card wide" id="modifica"><h2>{title}</h2><form class="stack-form pf" method="post" action="{PATH}">{tok}
<input type="hidden" name="old_key" value="{old}">
<label for="key">{key}</label><input type="text" id="key" name="key" required maxlength="40" pattern="[a-z0-9_\-]+" value="{key_v}"><span class="muted small">{key_hint}</span>
<label for="name">{name}</label><input type="text" id="name" name="name" required maxlength="60" value="{name_v}">
<label for="description">{desc}</label><input type="text" id="description" name="description" maxlength="400" value="{desc_v}">
<details><summary>{translations}</summary><div class="stack-form">{tr}</div></details>
<h3>{filters}</h3>
<div class="two"><div class="stack-form">{sites}{exclude_sites}{paths}{exclude_paths}<span class="muted small">{paths_hint}</span></div>
<div class="stack-form">{langs}{filetypes}{kinds}{exclude_kinds}<span class="muted small">{kinds_hint}</span>
<label for="max_age_days">{max_age}</label><select id="max_age_days" name="max_age_days">{ages}</select><span class="muted small">{age_hint}</span></div></div>
<h3>{weights_title}</h3>
{boosts}<span class="muted small">{boosts_hint}</span>
<label for="weights">{overrides_l}</label><input type="text" id="weights" name="weights" list="weights-list" spellcheck="false" value="{weights_v}"><datalist id="weights-list">{options}</datalist>
<span class="muted small">{overrides_hint}</span>
<details><summary>{options_title}</summary><p class="small">{options_list}</p></details>
<div><button class="btn primary" type="submit">{save}</button>{cancel}</div></form></section>"#,
        tok = token_field(state),
        old = esc(p.map_or("", |p| p.key.as_str())),
        key = t(l, "key"),
        key_v = esc(&v.key),
        key_hint = t(l, "key_hint"),
        name = t(l, "name"),
        name_v = esc(&v.name),
        desc = t(l, "description"),
        desc_v = esc(&v.description),
        translations = t(l, "translations"),
        filters = t(l, "filters"),
        sites = textarea("sites", t(l, "sites"), &v.sites.join("\n"), 3),
        exclude_sites = textarea("exclude_sites", t(l, "exclude_sites"), &v.exclude_sites.join("\n"), 3),
        paths = textarea("paths", t(l, "paths"), &v.paths.join("\n"), 3),
        exclude_paths = textarea("exclude_paths", t(l, "exclude_paths"), &v.exclude_paths.join("\n"), 3),
        paths_hint = t(l, "paths_hint"),
        langs = multi("langs", t(l, "langs"), &v.langs, langs(l)),
        filetypes = multi("filetypes", t(l, "filetypes"), &v.filetypes, filetypes),
        kinds = multi("kinds", t(l, "kinds"), &v.kinds, kinds(l)),
        exclude_kinds = multi("exclude_kinds", t(l, "exclude_kinds"), &v.exclude_kinds, kinds(l)),
        kinds_hint = t(l, "kinds_hint"),
        max_age = t(l, "max_age"),
        age_hint = t(l, "age_hint"),
        weights_title = t(l, "weights_title"),
        boosts = textarea("boosts", t(l, "boosts"), &boosts_text(&v.boosts), 3),
        boosts_hint = t(l, "boosts_hint"),
        overrides_l = t(l, "overrides"),
        weights_v = esc(&v.weights),
        overrides_hint = t(l, "overrides_hint"),
        options_title = t(l, "options_list"),
        save = t(l, "save"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn modulo_letto() {
        let o = |k: &str, v: &str| (k.to_string(), v.to_string());
        let pairs = vec![
            o("key", "prova"),
            o("name", "Prova"),
            o("name_en", "Test"),
            o("desc_en", ""),
            o("sites", "a.it\nb.it, c.it"),
            o("langs", ""),
            o("langs", "it"),
            o("langs", "en"),
            o("max_age_days", "30"),
            o("boosts", "1.5 wikipedia.org, treccani.it\n0,5 spam.it"),
            o("weights", "search.pagerank_weight=0.2"),
        ];
        let p = from_form(&pairs).unwrap();
        assert_eq!(p.sites, vec!["a.it", "b.it", "c.it"]);
        assert_eq!(p.langs, vec!["it", "en"]);
        assert_eq!(p.max_age_days, 30);
        assert_eq!(p.names.get("en").map(String::as_str), Some("Test"));
        assert!(p.descriptions.is_empty());
        assert_eq!(p.boosts, vec![SiteBoost { weight: 1.5, sites: vec!["wikipedia.org".into(), "treccani.it".into()] }, SiteBoost { weight: 0.5, sites: vec!["spam.it".into()] }]);
        assert_eq!(boosts_text(&p.boosts), "1.5 wikipedia.org treccani.it\n0.5 spam.it");
        assert!(from_form(&[o("boosts", "wikipedia.org 2")]).is_err());
    }
}
