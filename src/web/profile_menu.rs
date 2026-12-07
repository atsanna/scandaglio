// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
//! «Profile» menu of the Tools bar: the ranking profiles, with the one in use
//! marked; the link changes only the profile (pr=) of the same search.

use super::params::Params;
use super::util::esc;
use crate::i18n::L;
use crate::profiles::{Profile, NONE};
use std::sync::Arc;

/// The menu; empty if there are no profiles. `current` is the key of the profile in use.
pub(crate) fn profile_menu(p: &Params, list: &[Arc<Profile>], current: Option<&str>, l: L) -> String {
    if list.is_empty() {
        return String::new();
    }
    let lang = l.code();
    let none = l.t("tools.profile_none");
    let chosen = current.and_then(|k| list.iter().find(|x| x.key == k));
    let summary = chosen.map(|x| x.label(lang)).unwrap_or(none);
    let on = |sel: bool| if sel { r#" class="on""# } else { "" };
    let mut h = format!(
        r#"<details class="dd{}"><summary title="{}">{}</summary><div class="menu"><a{} href="{}">{none}</a>"#,
        if chosen.is_some() { " on" } else { "" },
        esc(l.t("tools.profile")),
        esc(summary),
        on(chosen.is_none()),
        esc(&p.profile_url(NONE)),
    );
    for x in list {
        h.push_str(&format!(
            r#"<a{} href="{}" title="{}">{}</a>"#,
            on(Some(x.key.as_str()) == current),
            esc(&p.profile_url(&x.key)),
            esc(x.about(lang)),
            esc(x.label(lang))
        ));
    }
    let note = chosen.map(|x| x.about(lang)).filter(|d| !d.is_empty()).unwrap_or(l.t("tools.profile_note"));
    h.push_str(&format!("<p>{}</p></div></details>", esc(note)));
    h
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_menu_entries() {
        let l = L::get("it");
        let p = Params { q: Some("roma".into()), ..Default::default() };
        assert_eq!(profile_menu(&p, &[], None, l), "");
        let mut x = Profile { key: "notizie".into(), name: "Notizie recenti".into(), description: "Solo pagine recenti".into(), ..Default::default() };
        x.names.insert("en".into(), "Recent news".into());
        let list = vec![Arc::new(x)];
        let h = profile_menu(&p, &list, Some("notizie"), l);
        assert!(h.contains(r#"<summary title="#) && h.contains(">Notizie recenti</summary>"));
        assert!(h.contains(r#"<a class="on" href="/search?q=roma&amp;pr=notizie""#));
        assert!(h.contains("pr=-"));
        assert!(h.contains("<p>Solo pagine recenti</p>"));
        let en = profile_menu(&p, &list, None, L::get("en"));
        assert!(en.contains(">Recent news</a>") && !en.contains(r#"<details class="dd on""#));
    }
}
