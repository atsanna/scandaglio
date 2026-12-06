//! Pagina iniziale con la carta nautica.

use super::layout::{page, search_form, footer, BRAND_SVG};
use super::params::Params;
use super::prefs::Prefs;
use super::util::{enc, esc, fmt_int_l, lang_name_l};
use super::state::AppState;
use axum::extract::State;
use axum::http::HeaderMap;
use axum::response::Html;
use std::sync::Arc;

/// Disegno della carta nautica (web/home.js): isobate, fondali, scandagli, sagola.
/// Effetti della home al posto della carta (web/home_fx.js), secondo data-fx.
const HOME_SCRIPT: &str = concat!("<script>{", include_str!("home.js"), "}{", include_str!("home_fx.js"), "}{", include_str!("home_look.js"), "}</script>");

/// Pannellino «Aspetto» della home: effetto e tema, cambiati al volo.
fn look_panel(prefs: &Prefs) -> String {
    let l = prefs.l;
    let current = prefs.effect();
    let fx: String = super::prefs::EFFECTS
        .iter()
        .map(|v| {
            format!(
                r#"<label><b><input type="radio" name="lfx" value="{v}"{}> {}</b><span>{}</span></label>"#,
                if *v == current { " checked" } else { "" },
                esc(l.t(&format!("settings.fx_{v}"))),
                esc(l.t(&format!("settings.fx_{v}_d")))
            )
        })
        .collect();
    let th = prefs.theme.as_deref().unwrap_or("");
    let theme: String = [("", "settings.theme_system"), ("light", "settings.theme_light"), ("dark", "settings.theme_dark")]
        .iter()
        .map(|(v, k)| format!(r#"<label><input type="radio" name="lth" value="{v}"{}> {}</label>"#, if *v == th { " checked" } else { "" }, esc(l.t(k))))
        .collect();
    format!(
        r#"<button class="lookbtn" type="button" aria-expanded="false" aria-controls="look"><svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3a9 9 0 1 0 0 18c1.1 0 1.6-.8 1.6-1.6 0-.5-.2-.8-.5-1.2-.3-.3-.5-.7-.5-1.2 0-.9.7-1.6 1.6-1.6H16a5 5 0 0 0 5-5C21 6.4 17 3 12 3z"/><circle cx="7.5" cy="11.5" r="1.3"/><circle cx="10" cy="7.5" r="1.3"/><circle cx="14.5" cy="7.5" r="1.3"/><circle cx="17" cy="11" r="1.3"/></svg><span>{}</span></button>
<div class="look" id="look" role="dialog" aria-label="{}" hidden><div class="lk-top"><h3>{}</h3><button class="lk-x" type="button" aria-label="×">×</button></div>
<p class="lk-h">{}</p><div class="lk-fx">{fx}</div><p class="lk-h">{}</p><div class="lk-th">{theme}</div><p class="lk-more"><a href="/impostazioni">{}</a></p></div>"#,
        esc(l.t("home.look_btn")),
        esc(l.t("home.look_title")),
        esc(l.t("home.look_title")),
        esc(l.t("home.look_fx")),
        esc(l.t("home.look_theme")),
        esc(l.t("home.look_more")),
    )
}

/// Esempi di operatori: chiavi del catalogo home.opN.q (la ricerca) e home.opN.d (la spiegazione).
const OPS: [&str; 6] = ["op1", "op2", "op3", "op4", "op5", "op6"];

pub(crate) async fn home(State(app): State<Arc<AppState>>, headers: HeaderMap) -> Html<String> {
    let e = app.engine();
    let prefs = Prefs::from_headers(&headers);
    let l = prefs.l;
    let s = e.stats();
    // In modalità offline le cifre sono quelle delle sole pagine dei pacchetti.
    let offline_mode = super::offline::mode();
    let (docs, hosts, langs) = if offline_mode { (s.offline.docs, s.offline.hosts, &s.offline.langs) } else { (s.docs, s.hosts, &s.langs) };
    let label = l.f("home.depth", &[("n", &fmt_int_l(docs, l))]);
    let example_lang = prefs.lang.clone().or_else(|| langs.first().map(|(c, _)| c.clone())).unwrap_or_else(|| "it".into());
    let mut ops_html = String::new();
    for op in OPS {
        let (q, d) = (l.t(&format!("home.{op}.q")), l.t(&format!("home.{op}.d")));
        ops_html.push_str(&format!(r#"<dt><a href="/search?q={}">{}</a></dt><dd>{}</dd>"#, enc(q), esc(q), esc(d)));
    }
    let lq = format!("{} lang:{example_lang}", l.t("home.lang_word"));
    ops_html.push_str(&format!(
        r#"<dt><a href="/search?q={}">{}</a></dt><dd>{}</dd>"#,
        enc(&lq),
        esc(&lq),
        esc(&l.f("home.lang_only", &[("lang", &lang_name_l(&example_lang, l))]))
    ));
    // Le pagine dei pacchetti offline (Kiwix) sono nel totale: si dice quante sono.
    let n_off = super::offline::pages(&app.data);
    let offline = if offline_mode {
        format!(r#"<p class="note">{} <a href="/aiuto#offline">{}</a></p>"#, esc(l.t("home.offline_mode")), esc(l.t("home.offline_link")))
    } else if n_off > 0 {
        format!(
            r#"<p class="note">{}</p>"#,
            l.f("home.offline_note", &[("n", &fmt_int_l(n_off.min(s.docs), l)), ("link", &format!(r#"<a href="/aiuto#offline">{}</a>"#, esc(l.t("home.offline_link"))))])
        )
    } else {
        String::new()
    };
    // Effetto della home: quello delle impostazioni o quello del sito; per
    // «Ricerche» gli esempi di operatori nella lingua della pagina e righe
    // generiche del crawler (nessuna ricerca vera di qualcuno).
    let fx = prefs.effect();
    let mut words: Vec<String> = OPS.iter().map(|op| l.t(&format!("home.{op}.q")).to_string()).collect();
    words.push(format!("lang:{example_lang}"));
    words.extend(["robots.txt · crawl-delay 1s", "sitemap.xml", "GET / 200 OK", "!w", "filetype:pdf", "intitle:"].map(String::from));
    let words = serde_json::to_string(&words).unwrap_or_else(|_| "[]".into());
    let buttons = format!(
        r#"<div class="btns"><button class="btn primary" type="submit">{}</button><button class="btn" type="submit" formaction="/fortunato">{}</button></div>"#,
        l.t("home.search_button"),
        l.t("home.lucky")
    );
    let body = format!(
        r#"<section class="sea" id="sea" data-fx="{}" data-words="{}"><svg id="chart" data-label="{}" aria-hidden="true"></svg>
<div class="hero"><span class="brand" role="heading" aria-level="1">{BRAND_SVG}Scandaglio</span>
<p>{}</p>{}</div></section>
<section class="below"><div class="wrap grid">
<div><h2>{}</h2><dl class="ops">{ops_html}</dl><p class="note"><a href="/aiuto">{}</a> · <a href="/avanzata">{}</a></p></div>
<div><h2>{}</h2><div class="figs">
<div><b>{}</b><span>{}</span></div><div><b>{}</b><span>{}</span></div><div><b>{}</b><span>{}</span></div></div>
{offline}<p class="note">{} <a href="/stats">{}</a></p></div>
</div></section>{}{}"#,
        esc(&fx),
        esc(&words),
        esc(&label),
        l.t("home.tagline"),
        search_form(&Params::default(), true, &buttons, l),
        l.t("nav.help"),
        l.t("home.all_operators"),
        l.t("nav.advanced"),
        l.t("home.index_today"),
        fmt_int_l(docs, l),
        l.t("home.pages"),
        fmt_int_l(hosts as u64, l),
        l.t("home.sites"),
        langs.iter().filter(|(c, _)| !c.is_empty()).count(),
        l.t("home.languages"),
        l.t("home.ranking_note"),
        l.t("home.full_stats"),
        look_panel(&prefs),
        footer(l)
    );
    page("Scandaglio", &prefs, &body, HOME_SCRIPT)
}
