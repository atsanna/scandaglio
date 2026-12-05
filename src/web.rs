//! Server web: pagina iniziale, risultati con Strumenti, Ricerca avanzata,
//! Impostazioni, copia cache, pagine simili, completamento, API JSON.
//! Nessuna risorsa esterna (font, script, icone): chi cerca non viene
//! tracciato da terzi. Le preferenze stanno in un cookie, solo sul browser.

use crate::search::{Engine, Results, SearchOptions};
use crate::text::lang_name;
use anyhow::Result;
use axum::extract::{Query, State};
use axum::http::{header, HeaderMap};
use axum::response::{Html, IntoResponse, Json, Redirect, Response};
use axum::routing::get;
use axum::Router;
use serde::Deserialize;
use std::sync::Arc;
use unicode_segmentation::UnicodeSegmentation;

pub fn esc(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

fn enc(s: &str) -> String {
    url::form_urlencoded::byte_serialize(s.as_bytes()).collect()
}

fn fmt_int(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push('.');
        }
        out.push(c);
    }
    out
}

const MONTHS: [&str; 12] = ["gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic"];

/// "3 ore fa" per le date recenti, altrimenti "5 mar 2024".
fn fmt_date(ts: i64) -> String {
    use chrono::Datelike;
    let now = chrono::Utc::now().timestamp();
    let ago = now - ts;
    if (0..3600).contains(&ago) {
        let m = (ago / 60).max(1);
        return if m == 1 { "1 minuto fa".into() } else { format!("{m} minuti fa") };
    }
    if (0..86_400).contains(&ago) {
        let h = ago / 3600;
        return if h == 1 { "1 ora fa".into() } else { format!("{h} ore fa") };
    }
    if (0..7 * 86_400).contains(&ago) {
        let d = ago / 86_400;
        return if d == 1 { "1 giorno fa".into() } else { format!("{d} giorni fa") };
    }
    match chrono::DateTime::from_timestamp(ts, 0) {
        Some(d) => format!("{} {} {}", d.day(), MONTHS[d.month0() as usize], d.year()),
        None => String::new(),
    }
}

/// Monogramma colorato al posto della favicon (che andrebbe chiesta al sito).
fn monogram(host: &str) -> String {
    let name = host.trim_start_matches("www.");
    let initial = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    let hue = crate::text::fnv64(name) % 360;
    format!(r#"<span class="mono" style="--h:{hue}" aria-hidden="true">{}</span>"#, esc(&initial))
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

fn lang_label(code: &str) -> String {
    let n = lang_name(code);
    if n == code { code.to_string() } else { format!("{} ({code})", capitalize(n)) }
}

// ---------------------------------------------------------------- preferenze

const COOKIE: &str = "scandaglio";

#[derive(Clone)]
struct Prefs {
    per_page: usize,
    new_tab: bool,
    lang: Option<String>,
    autocomplete: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { per_page: 10, new_tab: false, lang: None, autocomplete: true }
    }
}

impl Prefs {
    fn from_headers(h: &HeaderMap) -> Self {
        let mut p = Prefs::default();
        let Some(raw) = h.get(header::COOKIE).and_then(|v| v.to_str().ok()) else { return p };
        let Some(val) = raw.split(';').find_map(|c| c.trim().strip_prefix(&format!("{COOKIE}="))) else {
            return p;
        };
        for (k, v) in url::form_urlencoded::parse(val.as_bytes()) {
            match k.as_ref() {
                "n" => p.per_page = v.parse().unwrap_or(10),
                "tab" => p.new_tab = v == "1",
                "lang" if !v.is_empty() && v.len() <= 8 => p.lang = Some(v.to_lowercase()),
                "ac" => p.autocomplete = v != "0",
                _ => {}
            }
        }
        p.per_page = match p.per_page {
            10 | 20 | 30 | 50 => p.per_page,
            _ => 10,
        };
        p
    }

    fn to_cookie(&self) -> String {
        let mut s = url::form_urlencoded::Serializer::new(String::new());
        s.append_pair("n", &self.per_page.to_string());
        s.append_pair("tab", if self.new_tab { "1" } else { "0" });
        s.append_pair("lang", self.lang.as_deref().unwrap_or(""));
        s.append_pair("ac", if self.autocomplete { "1" } else { "0" });
        format!("{COOKIE}={}; Path=/; Max-Age=31536000; SameSite=Lax", s.finish())
    }
}

// ---------------------------------------------------------------- stile

const CSS: &str = r#"
/* VOICE everyday: a tool used many times a day, calm and exact
   IDEA a nautical chart: the sounding line measures the depth of the web
   PICTURE home: full-width chart with isobaths, soundings and a lead line dropping from the search box
   COLOUR white sea, chart blues for the shallows, navy ink, chart magenta as the only accent; night chart in dark
   TYPE system sans for the interface, italic serif for soundings as on real charts (no external fonts)
   LAYOUT home: chart band 60% of the screen with the search box, operators and figures below;
          results: slim header with chart pattern and tools row, results + "Affina" panel; phone: one column */
:root{color-scheme:light dark;
--bg:light-dark(#ffffff,#0a1322);--ink:light-dark(#0d1f33,#e2e9f2);--muted:light-dark(#4d6074,#97a8bb);
--line:light-dark(#d7e0ea,#22344d);--sea1:light-dark(#a9d4f2,#13375c);--sea2:light-dark(#cfe7f8,#0f2b49);
--sea3:light-dark(#eaf5fd,#0c2038);--land:light-dark(#efe1bb,#2b2617);--coast:light-dark(#8a7a4f,#6f6545);
--iso:light-dark(#6f9cc4,#3d6a98);--mag:light-dark(#b0127a,#f36cc3);--link:light-dark(#1a4db5,#93b9ff);
--visited:light-dark(#673aa6,#c9a2ff);--field:light-dark(#ffffff,#101c2e);--chip:light-dark(#eef3f8,#16263c);
--shadow:light-dark(0 6px 24px rgba(13,31,51,.16),0 6px 24px rgba(0,0,0,.55))}
*{box-sizing:border-box;min-width:0}
html{-webkit-text-size-adjust:100%}
body{margin:0;background:var(--bg);color:var(--ink);font:16px/1.55 "Inter","Segoe UI Variable","Segoe UI",system-ui,-apple-system,"Helvetica Neue",Arial,sans-serif;overflow-x:clip}
a{color:var(--link);text-decoration:none}
a:hover{text-decoration:underline}
.wrap{max-width:1240px;margin:0 auto;padding-left:max(16px,3vw);padding-right:max(16px,3vw)}
.brand{display:inline-flex;align-items:center;gap:.32em;color:var(--ink);font-weight:760;letter-spacing:-.025em;line-height:1}
.brand:hover{text-decoration:none}
.brand svg{width:.62em;height:1em;flex:none}
.brand .bob{fill:var(--mag)}
.brand .cord{stroke:var(--mag);stroke-width:2.2}
.search{position:relative;display:flex;align-items:stretch;width:100%;background:var(--field);border:1px solid color-mix(in srgb,var(--ink) 28%,transparent);border-radius:12px;transition:box-shadow .15s,border-color .15s}
.search:focus-within{border-color:var(--mag);box-shadow:0 0 0 3px color-mix(in srgb,var(--mag) 18%,transparent)}
.search.open{border-radius:12px 12px 0 0}
.search input{flex:1;border:0;background:transparent;color:var(--ink);font:inherit;font-size:17px;padding:13px 18px;outline:none;border-radius:12px 0 0 12px}
.search input::-webkit-search-cancel-button{cursor:pointer}
.search button{display:flex;align-items:center;gap:8px;border:0;border-left:1px solid var(--line);background:transparent;color:var(--ink);font:inherit;font-weight:600;padding:0 18px;cursor:pointer;border-radius:0 12px 12px 0}
.search button:hover{background:var(--chip)}
.search button svg{width:18px;height:18px;stroke:currentColor;fill:none;stroke-width:2}
.ac{position:absolute;left:-1px;right:-1px;top:100%;margin:0;padding:6px 0;list-style:none;background:var(--field);border:1px solid var(--mag);border-top:1px solid var(--line);border-radius:0 0 12px 12px;box-shadow:var(--shadow);z-index:20}
.ac li{padding:8px 18px;cursor:pointer;display:flex;gap:12px;align-items:center}
.ac li svg{width:15px;height:15px;stroke:var(--muted);fill:none;stroke-width:2;flex:none}
.ac li b{font-weight:700}
.ac li[aria-selected=true],.ac li:hover{background:var(--chip)}
/* home */
.sea{position:relative;min-height:clamp(470px,64svh,680px);background:var(--sea3);overflow:hidden;border-bottom:1px solid var(--line)}
.sea>svg{position:absolute;inset:0;width:100%;height:100%}
.sea svg text{paint-order:stroke;stroke:var(--sea3);stroke-width:4px;font-family:"Iowan Old Style","Palatino Linotype",Palatino,Georgia,serif;font-style:italic}
.hero{position:relative;display:flex;flex-direction:column;align-items:center;padding:clamp(56px,11svh,120px) 16px 0;max-width:700px;margin:0 auto}
.hero .brand{font-size:clamp(44px,8vw,68px)}
.hero p{margin:12px 0 26px;color:var(--muted);font-size:17px;text-align:center}
.hero form{width:100%}
.hero .search{box-shadow:0 2px 10px rgba(13,31,51,.10)}
.btns{display:flex;justify-content:center;flex-wrap:wrap;gap:10px;margin-top:16px}
.btn{font:inherit;font-size:15px;font-weight:600;color:var(--ink);background:var(--field);border:1px solid var(--line);border-radius:8px;padding:9px 16px;cursor:pointer}
.btn:hover{border-color:color-mix(in srgb,var(--ink) 40%,transparent);text-decoration:none}
.btn.primary{background:var(--ink);color:var(--bg);border-color:var(--ink)}
.below{padding-block:clamp(28px,4vw,52px)}
.below .grid{display:grid;grid-template-columns:minmax(0,1.5fr) minmax(0,1fr);gap:clamp(24px,4vw,64px)}
.below h2{font-size:22px;letter-spacing:-.015em;margin:0 0 14px}
.ops{display:grid;grid-template-columns:max-content 1fr;gap:0 20px;margin:0}
.ops dt,.ops dd{margin:0;padding:9px 0;border-top:1px solid var(--line)}
.ops dt a{font-family:ui-monospace,"SF Mono",Menlo,Consolas,monospace;font-size:14px;background:var(--chip);color:var(--ink);padding:2px 7px;border-radius:5px;overflow-wrap:anywhere}
.ops dd{color:var(--muted)}
.figs{display:grid;grid-template-columns:repeat(auto-fit,minmax(8.5em,1fr));gap:18px;margin:0}
.figs div{border-top:2px solid var(--ink);padding-top:8px}
.figs b{display:block;font-size:clamp(26px,3.4vw,34px);letter-spacing:-.02em;line-height:1.1;font-variant-numeric:tabular-nums;white-space:nowrap}
.figs span{color:var(--muted);font-size:14px}
.below .note{color:var(--muted);font-size:14px;margin:18px 0 0}
footer{border-top:1px solid var(--line);color:var(--muted);font-size:14px;padding-block:18px}
footer .wrap{display:flex;flex-wrap:wrap;gap:6px 22px}
footer a{color:var(--muted)}
/* results header and tools */
.top{background:var(--sea3);border-bottom:1px solid var(--line);background-image:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='240' height='64'%3E%3Cg fill='none' stroke='%236f9cc4' stroke-opacity='.35'%3E%3Cpath d='M0 14c40-9 80 9 120 0s80 9 120 0'/%3E%3Cpath d='M0 34c40-9 80 9 120 0s80 9 120 0' stroke-dasharray='5 4'/%3E%3Cpath d='M0 54c40-9 80 9 120 0s80 9 120 0'/%3E%3C/g%3E%3C/svg%3E")}
.top .wrap{display:grid;grid-template-columns:170px minmax(0,640px) minmax(0,1fr);align-items:start;gap:0 24px;padding-block:16px 0}
.top .brand{font-size:27px;margin-top:10px}
.top .qcol{grid-column:2}
.tools{display:flex;flex-wrap:wrap;align-items:center;gap:2px 4px;margin:10px 0 0;font-size:14px}
.tools .sp{flex:1}
.tools>a{color:var(--muted);padding:8px 8px}
.dd{position:relative}
.dd summary{list-style:none;cursor:pointer;color:var(--muted);padding:8px 8px;border-bottom:3px solid transparent;white-space:nowrap}
.dd summary::-webkit-details-marker{display:none}
.dd summary::after{content:"";display:inline-block;width:6px;height:6px;margin:0 2px 3px 7px;border-right:1.5px solid currentColor;border-bottom:1.5px solid currentColor;transform:rotate(45deg)}
.dd summary:hover{color:var(--ink)}
.dd.on summary{color:var(--ink);font-weight:650;border-bottom-color:var(--mag)}
.dd[open] summary{color:var(--ink)}
.menu{position:absolute;left:0;top:100%;z-index:15;min-width:220px;background:var(--field);border:1px solid var(--line);border-radius:10px;box-shadow:var(--shadow);padding:6px 0;margin-top:4px}
.menu a{display:block;padding:8px 16px;color:var(--ink)}
.menu a:hover{background:var(--chip);text-decoration:none}
.menu a.on{font-weight:700}
.menu a.on::before{content:"";display:inline-block;width:6px;height:10px;margin:0 9px 2px -2px;border-right:2px solid var(--mag);border-bottom:2px solid var(--mag);transform:rotate(45deg)}
.menu p{margin:6px 16px 4px;padding-top:8px;border-top:1px solid var(--line);color:var(--muted);font-size:13px;max-width:260px}
.tools .clear{color:var(--link);padding:8px}
.dd.right .menu{left:auto;right:0}
/* results */
.layout{display:grid;grid-template-columns:170px minmax(0,640px) minmax(0,280px);gap:24px 24px;padding-block:6px 40px}
.layout>.res{grid-column:2}
.layout>aside{grid-column:3}
.meta{color:var(--muted);font-size:14px;margin:14px 0 18px;font-variant-numeric:tabular-nums}
.note{margin:0 0 18px}
.note.spell a{font-weight:650}
.note.warn{color:var(--muted);border-left:3px solid var(--sea1);padding:2px 0 2px 12px}
.simhead{margin:16px 0 18px;font-size:15px}
.simhead b{font-weight:650}
.hit{margin:0 0 28px}
.crumb{display:flex;align-items:center;gap:8px;font-size:14px;color:var(--muted);line-height:1.3}
.crumb .path{overflow:hidden;white-space:nowrap;text-overflow:ellipsis}
.crumb .host{color:var(--ink)}
.mono{flex:none;display:grid;place-items:center;width:26px;height:26px;border-radius:50%;background:hsl(var(--h) 42% 44%);color:#fff;font-size:13px;font-weight:700}
.lang{flex:none;font-size:12px;font-weight:600;color:var(--muted);background:var(--chip);border-radius:4px;padding:1px 6px}
.more summary{padding:2px 8px;border:0;font-size:18px;line-height:1;letter-spacing:1px}
.more summary::after{display:none}
.more .menu{left:auto;right:0}
.hit h3{margin:6px 0 4px;font-size:20px;font-weight:500;line-height:1.3;letter-spacing:-.01em}
.hit h3 a:visited{color:var(--visited)}
.snip{margin:0;font-size:15px;line-height:1.55;overflow-wrap:anywhere}
.snip b{font-weight:650;color:var(--ink)}
.snip .date{color:var(--muted)}
.related{margin:38px 0 0}
.related h2{font-size:20px;margin:0 0 12px}
.related div{display:grid;grid-template-columns:repeat(2,minmax(0,1fr));gap:10px}
.related a{display:flex;align-items:center;gap:12px;background:var(--chip);color:var(--ink);border-radius:999px;padding:10px 16px;overflow:hidden}
.related a span{overflow:hidden;white-space:nowrap;text-overflow:ellipsis}
.related a b{font-weight:700}
.related svg{width:16px;height:16px;stroke:var(--muted);fill:none;stroke-width:2;flex:none}
aside .panel{position:sticky;top:16px;margin-top:14px;border:1px solid var(--line);border-radius:12px;padding:16px 18px}
aside h2{font-size:16px;margin:0 0 6px}
aside h3{font-size:14px;color:var(--muted);font-weight:600;margin:14px 0 4px}
.facet{display:grid;grid-template-columns:minmax(0,1fr) auto;gap:2px 10px;font-size:14px}
.facet a{overflow:hidden;white-space:nowrap;text-overflow:ellipsis;padding:3px 0}
.facet a.on{font-weight:700;color:var(--ink)}
.facet span{color:var(--muted);font-variant-numeric:tabular-nums;padding:3px 0}
.pager{display:flex;flex-wrap:wrap;gap:4px;align-items:center;margin:36px 0 0}
.pager a,.pager span{min-width:40px;text-align:center;padding:8px 10px;border-radius:8px;font-variant-numeric:tabular-nums}
.pager a:hover{background:var(--chip);text-decoration:none}
.pager .cur{background:var(--ink);color:var(--bg);font-weight:700}
.empty{margin:26px 0}
.empty ul{color:var(--muted);padding-left:20px}
/* documents: stats, help, advanced, settings, cache */
.doc{padding-block:28px 48px}
.doc h1{font-size:clamp(30px,4vw,40px);letter-spacing:-.02em;line-height:1.1;margin:0 0 20px}
.doc h2{font-size:20px;margin:34px 0 12px}
.doc p{max-width:68ch}
.bars{display:grid;grid-template-columns:max-content minmax(0,1fr) max-content;gap:6px 14px;align-items:center;font-size:15px}
.bars .bar{height:14px;background:var(--sea1);border-radius:0 3px 3px 0}
.bars .bar.lead{background:var(--mag)}
.bars .n{font-variant-numeric:tabular-nums;color:var(--muted);text-align:right}
.form{display:grid;grid-template-columns:minmax(0,250px) minmax(0,520px);gap:6px 28px;align-items:center;max-width:820px}
.form h2{grid-column:1/-1;margin:22px 0 0;font-size:18px}
.form label{font-weight:600}
.form .hint{grid-column:2;color:var(--muted);font-size:14px;margin:0 0 12px}
.form .hint code{white-space:nowrap}
.form input[type=text],.form select{font:inherit;font-size:16px;color:var(--ink);background:var(--field);border:1px solid color-mix(in srgb,var(--ink) 28%,transparent);border-radius:8px;padding:9px 12px;width:100%}
.form input[type=text]:focus,.form select:focus{outline:none;border-color:var(--mag);box-shadow:0 0 0 3px color-mix(in srgb,var(--mag) 18%,transparent)}
.form .actions{grid-column:2;display:flex;flex-wrap:wrap;gap:10px;margin-top:14px}
.choices{display:flex;flex-wrap:wrap;gap:8px 20px}
.choices label{font-weight:400;display:flex;align-items:center;gap:7px;cursor:pointer}
.choices input{width:18px;height:18px;accent-color:var(--mag)}
.saved{background:var(--sea2);border-radius:8px;padding:10px 14px;display:inline-block}
.cachebar{background:var(--sea2);border-bottom:1px solid var(--line);padding-block:12px;font-size:14px}
.cachebar p{margin:2px 0}
.cachetext{max-width:760px;padding-block:24px 48px}
.cachetext h1{font-size:28px;letter-spacing:-.015em;line-height:1.2}
.cachetext p{margin:0 0 12px;overflow-wrap:anywhere}
mark{background:color-mix(in srgb,var(--mag) 22%,transparent);color:inherit;border-radius:2px;padding:0 1px}
code{background:var(--chip);padding:1px 5px;border-radius:4px}
@media (max-width:1100px){.layout{grid-template-columns:minmax(0,640px) minmax(0,260px)}.layout>.res{grid-column:1}.layout>aside{grid-column:2}.top .wrap{grid-template-columns:auto minmax(0,640px)}}
@media (max-width:820px){.layout{grid-template-columns:minmax(0,1fr)}.layout>aside{grid-column:1}aside .panel{position:static}.below .grid{grid-template-columns:minmax(0,1fr)}.form{grid-template-columns:minmax(0,1fr)}.form .actions,.form .hint{grid-column:1}.form label,.form>span:not(.hint){margin-top:8px}}
@media (max-width:600px){.top .wrap{grid-template-columns:minmax(0,1fr);gap:10px;padding-block:12px 0}.top .qcol{grid-column:1}.top .brand{font-size:23px;margin-top:0}.search button span{display:none}.hit h3{font-size:18px}.ops{grid-template-columns:minmax(0,1fr)}.ops dd{border-top:0;padding-top:0}.related div{grid-template-columns:minmax(0,1fr)}.tools .sp{display:none}}
@media (prefers-reduced-motion:reduce){*{transition:none!important;animation:none!important}}
"#;

const BRAND_SVG: &str = r#"<svg viewBox="0 0 20 32" aria-hidden="true"><line class="cord" x1="10" y1="0" x2="10" y2="13"/><path class="bob" d="M6 13h8l3 15a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4z"/></svg>"#;
const SEARCH_ICON: &str = r#"<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5 21 21"/></svg>"#;

/// Completamento nella casella di ricerca e chiusura dei menu a tendina.
const COMMON_SCRIPT: &str = r#"<script>{
const esc=s=>s.replace(/[&<>"']/g,c=>({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
document.addEventListener('click',e=>{document.querySelectorAll('details.dd[open]').forEach(d=>{if(!d.contains(e.target))d.open=false})});
document.addEventListener('keydown',e=>{if(e.key==='Escape')document.querySelectorAll('details.dd[open]').forEach(d=>d.open=false)});
const i=document.getElementById('q');
if(i&&document.body.dataset.ac==='1'){
  const box=i.closest('.search'),ul=document.createElement('ul');
  ul.className='ac';ul.id='ac-list';ul.setAttribute('role','listbox');ul.hidden=true;box.appendChild(ul);
  i.setAttribute('role','combobox');i.setAttribute('aria-autocomplete','list');i.setAttribute('aria-controls','ac-list');i.setAttribute('aria-expanded','false');
  const icon='<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5 21 21"/></svg>';
  let items=[],sel=-1,timer=0,typed='',asked='';
  const paint=()=>{[...ul.children].forEach((li,k)=>li.setAttribute('aria-selected',k===sel?'true':'false'));
    if(sel>=0)i.setAttribute('aria-activedescendant','ac'+sel);else i.removeAttribute('aria-activedescendant')};
  const show=list=>{items=list;sel=-1;
    ul.innerHTML=list.map((s,k)=>{const head=s.startsWith(typed)?esc(typed)+'<b>'+esc(s.slice(typed.length))+'</b>':esc(s);
      return `<li role="option" id="ac${k}" aria-selected="false">${icon}<span>${head}</span></li>`}).join('');
    ul.hidden=!list.length;box.classList.toggle('open',!!list.length);i.setAttribute('aria-expanded',list.length?'true':'false')};
  i.addEventListener('input',()=>{typed=i.value;clearTimeout(timer);timer=setTimeout(async()=>{const v=i.value;
    if(v===asked)return;asked=v;if(!v.trim()){show([]);return}
    try{const r=await fetch('/suggest?q='+encodeURIComponent(v));const list=await r.json();if(i.value===v)show(list)}catch(err){}},110)});
  i.addEventListener('keydown',e=>{if(ul.hidden)return;
    if(e.key==='ArrowDown'||e.key==='ArrowUp'){e.preventDefault();const n=items.length;
      sel=e.key==='ArrowDown'?(sel+1>=n?-1:sel+1):(sel-1<-1?n-1:sel-1);i.value=sel>=0?items[sel]:typed;paint()}
    else if(e.key==='Escape'){show([])}});
  ul.addEventListener('mousedown',e=>{const li=e.target.closest('li');if(!li)return;e.preventDefault();
    i.value=items[+li.id.slice(2)];show([]);i.form.submit()});
  i.addEventListener('blur',()=>setTimeout(()=>show([]),120));
}
}</script>"#;

fn brand() -> String {
    format!(r#"<a class="brand" href="/" aria-label="Scandaglio, pagina iniziale">{BRAND_SVG}Scandaglio</a>"#)
}

fn page(title: &str, prefs: &Prefs, body: &str, script: &str) -> Html<String> {
    Html(format!(
        r#"<!DOCTYPE html><html lang="it"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="light dark">
<title>{}</title><style>{CSS}</style></head><body data-ac="{}">{body}{COMMON_SCRIPT}{script}</body></html>"#,
        esc(title),
        if prefs.autocomplete { "1" } else { "0" }
    ))
}

/// Parametri della pagina dei risultati.
#[derive(Deserialize, Default, Clone)]
struct Params {
    q: Option<String>,
    p: Option<usize>,
    /// Periodo: h, d, w, m, y.
    t: Option<String>,
    /// Lingua dei risultati.
    lr: Option<String>,
    /// Alla lettera.
    v: Option<String>,
    /// Pagine simili a questo id.
    simili: Option<u64>,
}

impl Params {
    fn q(&self) -> String {
        self.q.clone().unwrap_or_default()
    }
    fn t(&self) -> Option<&str> {
        self.t.as_deref().filter(|t| PERIODS.iter().any(|(k, _, _)| k == t))
    }
    fn lr(&self) -> Option<&str> {
        self.lr.as_deref().filter(|l| !l.is_empty() && l.len() <= 8 && l.chars().all(|c| c.is_ascii_alphabetic()))
    }
    fn verbatim(&self) -> bool {
        self.v.as_deref() == Some("1")
    }
    /// URL della ricerca con uno o più parametri cambiati.
    fn url(&self, q: &str, t: Option<&str>, lr: Option<&str>, v: bool) -> String {
        let mut s = format!("/search?q={}", enc(q));
        if let Some(t) = t {
            s.push_str(&format!("&t={t}"));
        }
        if let Some(l) = lr {
            s.push_str(&format!("&lr={}", enc(l)));
        }
        if v {
            s.push_str("&v=1");
        }
        s
    }
    fn same(&self, q: &str) -> String {
        self.url(q, self.t(), self.lr(), self.verbatim())
    }
}

const PERIODS: [(&str, &str, i64); 5] = [
    ("h", "Ultima ora", 3600),
    ("d", "Ultime 24 ore", 86_400),
    ("w", "Ultima settimana", 7 * 86_400),
    ("m", "Ultimo mese", 31 * 86_400),
    ("y", "Ultimo anno", 366 * 86_400),
];

fn search_form(p: &Params, autofocus: bool, extra: &str) -> String {
    let mut hidden = String::new();
    if let Some(t) = p.t() {
        hidden.push_str(&format!(r#"<input type="hidden" name="t" value="{t}">"#));
    }
    if let Some(l) = p.lr() {
        hidden.push_str(&format!(r#"<input type="hidden" name="lr" value="{}">"#, esc(l)));
    }
    if p.verbatim() {
        hidden.push_str(r#"<input type="hidden" name="v" value="1">"#);
    }
    format!(
        r#"<form action="/search" method="get" role="search"><div class="search">
<input id="q" name="q" type="search" value="{}" aria-label="Cerca nel web" placeholder="Cerca nel web" autocomplete="off" spellcheck="false" enterkeyhint="search"{}>
<button type="submit" aria-label="Cerca">{SEARCH_ICON}<span>Cerca</span></button></div>{hidden}{extra}</form>"#,
        esc(&p.q()),
        if autofocus { " autofocus" } else { "" }
    )
}

fn footer() -> String {
    r#"<footer><div class="wrap"><a href="/">Scandaglio</a><a href="/aiuto">Come cercare</a><a href="/avanzata">Ricerca avanzata</a><a href="/impostazioni">Impostazioni</a><a href="/stats">Statistiche dell'indice</a><a href="/api/search?q=esempio">API JSON</a><span>Nessun tracciamento, nessuna risorsa esterna</span></div></footer>"#.to_string()
}

fn header(p: &Params, tools: &str) -> String {
    format!(
        r#"<header class="top"><div class="wrap">{}<div class="qcol">{}{tools}</div></div></header>"#,
        brand(),
        search_form(p, false, "")
    )
}

fn simple_header() -> String {
    header(&Params::default(), &format!(r#"<nav class="tools">{MORE_MENU}</nav>"#))
}

/// Barra Strumenti: periodo, lingua, alla lettera.
fn tools_bar(p: &Params, e: &Engine, res: Option<&Results>) -> String {
    let q = p.q();
    let (t, lr, v) = (p.t(), p.lr(), p.verbatim());
    let mut h = String::from(r#"<nav class="tools" aria-label="Strumenti di ricerca">"#);

    let cur = PERIODS.iter().find(|(k, _, _)| Some(*k) == t).map(|(_, l, _)| *l).unwrap_or("Qualsiasi data");
    let s = e.stats();
    h.push_str(&format!(
        r#"<details class="dd{}"><summary>{cur}</summary><div class="menu"><a{} href="{}">Qualsiasi data</a>"#,
        if t.is_some() { " on" } else { "" },
        if t.is_none() { r#" class="on""# } else { "" },
        esc(&p.url(&q, None, lr, v))
    ));
    for (k, label, _) in PERIODS {
        h.push_str(&format!(
            r#"<a{} href="{}">{label}</a>"#,
            if Some(k) == t { r#" class="on""# } else { "" },
            esc(&p.url(&q, Some(k), lr, v))
        ));
    }
    h.push_str(&format!(
        r#"<p>Conta solo le pagine che dichiarano quando sono state pubblicate: {} su {}.</p></div></details>"#,
        fmt_int(s.dated),
        fmt_int(s.docs)
    ));

    let cur = lr.map(lang_label).unwrap_or_else(|| "Qualsiasi lingua".into());
    h.push_str(&format!(
        r#"<details class="dd{}"><summary>{}</summary><div class="menu"><a{} href="{}">Qualsiasi lingua</a>"#,
        if lr.is_some() { " on" } else { "" },
        esc(&cur),
        if lr.is_none() { r#" class="on""# } else { "" },
        esc(&p.url(&q, t, None, v))
    ));
    let mut langs: Vec<String> = res.map(|r| r.facet_langs.iter().map(|(l, _)| l.clone()).collect()).unwrap_or_default();
    for (l, _) in s.langs.iter().take(10) {
        if !l.is_empty() && !langs.contains(l) {
            langs.push(l.clone());
        }
    }
    if let Some(l) = lr {
        if !langs.iter().any(|x| x == l) {
            langs.insert(0, l.to_string());
        }
    }
    for l in langs.iter().take(12) {
        h.push_str(&format!(
            r#"<a{} href="{}">{}</a>"#,
            if Some(l.as_str()) == lr { r#" class="on""# } else { "" },
            esc(&p.url(&q, t, Some(l), v)),
            esc(&lang_label(l))
        ));
    }
    h.push_str("</div></details>");

    h.push_str(&format!(
        r#"<details class="dd{}"><summary>{}</summary><div class="menu"><a{} href="{}">Tutti i risultati</a><a{} href="{}">Alla lettera</a><p>Alla lettera cerca le parole esattamente come le scrivi: niente forme flesse, niente correzioni.</p></div></details>"#,
        if v { " on" } else { "" },
        if v { "Alla lettera" } else { "Tutti i risultati" },
        if !v { r#" class="on""# } else { "" },
        esc(&p.url(&q, t, lr, false)),
        if v { r#" class="on""# } else { "" },
        esc(&p.url(&q, t, lr, true))
    ));
    if t.is_some() || lr.is_some() || v {
        h.push_str(&format!(r#"<a class="clear" href="{}">Cancella</a>"#, esc(&p.url(&q, None, None, false))));
    }
    h.push_str(MORE_MENU);
    h.push_str("</nav>");
    h
}

/// Menu con le pagine di servizio, a destra nella barra Strumenti.
const MORE_MENU: &str = r#"<span class="sp"></span><details class="dd right"><summary>Altro</summary><div class="menu"><a href="/avanzata">Ricerca avanzata</a><a href="/impostazioni">Impostazioni</a><a href="/aiuto">Come cercare</a><a href="/stats">Statistiche dell'indice</a></div></details>"#;

fn options(p: &Params, prefs: &Prefs) -> SearchOptions {
    let now = chrono::Utc::now().timestamp();
    SearchOptions {
        page: p.p.unwrap_or(1).clamp(1, 60),
        per_page: prefs.per_page,
        since: p.t().and_then(|t| PERIODS.iter().find(|(k, _, _)| *k == t)).map(|(_, _, s)| now - s),
        lang: p.lr().map(String::from),
        verbatim: p.verbatim(),
        pref_lang: prefs.lang.clone(),
    }
}

// ---------------------------------------------------------------- pagine

/// Disegno della carta nautica in cima alla pagina iniziale: isobate, aree di
/// fondale, scandagli sparsi e la sagola che scende dal campo di ricerca.
const HOME_SCRIPT: &str = r#"<script>{
const sea=document.getElementById('sea'),s=document.getElementById('chart'),box=sea.querySelector('.search'),hero=sea.querySelector('.hero'),btns=sea.querySelector('.btns');
const depths=[0,5,10,20,50,100,200,500];
const label=s.dataset.label;
const draw=()=>{
  const W=sea.clientWidth,H=sea.clientHeight;let seed=11;
  const rnd=()=>(seed=seed*16807%2147483647)/2147483647;
  const n=depths.length,step=W<600?10:14;
  const waves=depths.map((d,k)=>({a:8+rnd()*22,f1:.002+rnd()*.004,p1:rnd()*6.3,b:4+rnd()*10,f2:.009+rnd()*.01,p2:rnd()*6.3,base:H*(.05+k*(.94/(n-1)))}));
  const yAt=(w,x)=>w.base+w.a*Math.sin(x*w.f1+w.p1)+w.b*Math.sin(x*w.f2+w.p2);
  const pts=w=>{const p=[];for(let x=-step;x<=W+step;x+=step)p.push([x,yAt(w,x)]);return p};
  const lines=waves.map(pts);
  const path=p=>p.map((q,i)=>(i?'L':'M')+q[0].toFixed(1)+' '+q[1].toFixed(1)).join('');
  const fills=['var(--land)','var(--sea1)','var(--sea2)','var(--sea2)'];
  let out='';
  out+=`<path d="M${-step} -10 L${W+step} -10 L${path(lines[0]).slice(1)} Z" fill="var(--land)"/>`;
  for(let k=0;k<3;k++){const top=lines[k],bot=lines[k+1].slice().reverse();
    out+=`<path d="${path(top)}L${bot.map(q=>q[0].toFixed(1)+' '+q[1].toFixed(1)).join('L')}Z" fill="${fills[k+1]}"/>`}
  out+=`<path d="${path(lines[0])}" fill="none" stroke="var(--coast)" stroke-width="1.5"/>`;
  lines.slice(1).forEach((p,i)=>{out+=`<path d="${path(p)}" fill="none" stroke="var(--iso)" stroke-width="1" ${i===1?'stroke-dasharray="6 4"':''} opacity=".8"/>`});
  const sr=sea.getBoundingClientRect(),hr=hero.getBoundingClientRect(),fr=box.getBoundingClientRect(),br=btns.getBoundingClientRect();
  const boxr={x0:hr.left-sr.left-30,x1:hr.right-sr.left+30,y0:hr.top-sr.top-10,y1:br.bottom-sr.top+24};
  const fx=fr.left-sr.left+Math.min(64,fr.width*.12),fy=fr.bottom-sr.top;
  const lb=H-46;
  const clear=(x,y)=>!(x>boxr.x0&&x<boxr.x1&&y>boxr.y0&&y<boxr.y1)&&Math.abs(x-fx)>60&&!(x>fx-20&&x<fx+250&&y>lb-34&&y<lb+20);
  for(let k=1;k<n;k++){const w=waves[k];for(let i=0;i<3;i++){const x=W*(.12+.38*i)+rnd()*60;const y=yAt(w,x);
    if(clear(x,y)&&x<W-30)out+=`<text x="${x.toFixed(0)}" y="${(y+5).toFixed(0)}" font-size="13" fill="var(--iso)" text-anchor="middle">${depths[k]}</text>`}}
  const count=Math.round(W*H/9000);
  for(let i=0;i<count;i++){const x=12+rnd()*(W-24),y=12+rnd()*(H-24);let k=0;while(k<n-1&&y>yAt(waves[k+1],x))k++;
    if(k===0||!clear(x,y))continue;const lo=depths[k],hi=depths[Math.min(k+1,n-1)];const d=Math.round(lo+rnd()*(hi-lo));
    out+=`<text x="${x.toFixed(0)}" y="${y.toFixed(0)}" font-size="13" fill="var(--muted)" opacity=".75" text-anchor="middle">${d}</text>`}
  if(lb>fy+60){
    out+=`<line x1="${fx}" y1="${fy}" x2="${fx}" y2="${lb-18}" stroke="var(--mag)" stroke-width="1.6"/>`;
    for(let y=fy+28;y<lb-26;y+=28)out+=`<line x1="${fx-4}" y1="${y}" x2="${fx+4}" y2="${y}" stroke="var(--mag)" stroke-width="1.6"/>`;
    out+=`<path d="M${fx-4} ${lb-18}h8l3.5 17a4 4 0 0 1-4 4.5h-7a4 4 0 0 1-4-4.5z" fill="var(--mag)"/>`;
    out+=`<text x="${fx+16}" y="${lb}" font-size="15" fill="var(--mag)">${label}</text>`}
  s.setAttribute('viewBox',`0 0 ${W} ${H}`);s.innerHTML=out};
const ro=new ResizeObserver(draw);ro.observe(sea);
}</script>"#;

async fn home(State(e): State<Arc<Engine>>, headers: HeaderMap) -> Html<String> {
    let prefs = Prefs::from_headers(&headers);
    let s = e.stats();
    let label = format!("{} pagine di profondità", fmt_int(s.docs));
    let example_lang = prefs.lang.clone().or_else(|| s.langs.first().map(|(l, _)| l.clone())).unwrap_or_else(|| "it".into());
    let ops = [
        ("roma OR milano", "almeno una delle parole"),
        ("\"sistema solare\"", "la frase esatta, parola per parola"),
        ("linux -windows", "esclude le pagine che contengono una parola"),
        ("intitle:storia", "la parola deve essere nel titolo"),
        ("storia site:wikipedia.org", "solo da un sito, sottodomini compresi"),
        ("elezioni after:2025-01-01", "pubblicate dopo una data (anche before:)"),
    ];
    let mut ops_html = String::new();
    for (q, d) in ops {
        ops_html.push_str(&format!(r#"<dt><a href="/search?q={}">{}</a></dt><dd>{}</dd>"#, enc(q), esc(q), esc(d)));
    }
    let lq = format!("musica lang:{example_lang}");
    ops_html.push_str(&format!(
        r#"<dt><a href="/search?q={}">{}</a></dt><dd>solo pagine in una lingua ({})</dd>"#,
        enc(&lq),
        esc(&lq),
        esc(lang_name(&example_lang))
    ));
    let buttons = r#"<div class="btns"><button class="btn primary" type="submit">Cerca con Scandaglio</button><button class="btn" type="submit" formaction="/fortunato">Mi sento fortunato</button></div>"#;
    let body = format!(
        r#"<section class="sea" id="sea"><svg id="chart" data-label="{}" aria-hidden="true"></svg>
<div class="hero"><span class="brand" role="heading" aria-level="1">{BRAND_SVG}Scandaglio</span>
<p>Cerca nel web, in tutte le lingue.</p>{}</div></section>
<section class="below"><div class="wrap grid">
<div><h2>Come cercare</h2><dl class="ops">{ops_html}</dl><p class="note"><a href="/aiuto">Tutti gli operatori</a> · <a href="/avanzata">Ricerca avanzata</a></p></div>
<div><h2>L'indice oggi</h2><div class="figs">
<div><b>{}</b><span>pagine</span></div><div><b>{}</b><span>siti</span></div><div><b>{}</b><span>lingue</span></div></div>
<p class="note">I risultati sono ordinati per pertinenza del testo, importanza della pagina (PageRank) e parole dei link che la citano. Le forme flesse contano in 18 lingue. <a href="/stats">Statistiche complete</a></p></div>
</div></section>{}"#,
        esc(&label),
        search_form(&Params::default(), true, buttons),
        fmt_int(s.docs),
        fmt_int(s.hosts as u64),
        s.langs.iter().filter(|(l, _)| !l.is_empty()).count(),
        footer()
    );
    page("Scandaglio", &prefs, &body, HOME_SCRIPT)
}

/// Sostituisce (o aggiunge) un operatore `chiave:valore` nella query.
fn with_operator(q: &str, key: &str, value: &str) -> String {
    let prefix = format!("{key}:");
    let mut parts: Vec<&str> = q.split_whitespace().filter(|t| !t.starts_with(&prefix)).collect();
    let op = format!("{prefix}{value}");
    parts.push(&op);
    parts.join(" ")
}

fn without_operator(q: &str, key: &str) -> String {
    let prefix = format!("{key}:");
    q.split_whitespace().filter(|t| !t.starts_with(&prefix)).collect::<Vec<_>>().join(" ")
}

fn current_operator(q: &str, key: &str) -> Option<String> {
    let prefix = format!("{key}:");
    q.split_whitespace().find_map(|t| t.strip_prefix(&prefix).map(|v| v.to_lowercase()))
}

fn facets_panel(p: &Params, res: &Results) -> String {
    let q = p.q();
    let langs_shown = res.facet_langs.len() >= 2 && p.lr().is_none();
    let sites_shown = res.facet_sites.len() >= 2 || current_operator(&q, "site").is_some();
    if !langs_shown && !sites_shown {
        return String::new();
    }
    let mut h = String::from(r#"<aside><div class="panel"><h2>Affina</h2>"#);
    if langs_shown {
        h.push_str(r#"<h3>Lingua</h3><div class="facet">"#);
        for (l, n) in &res.facet_langs {
            h.push_str(&format!(
                r#"<a href="{}">{}</a><span>{n}</span>"#,
                esc(&p.url(&q, p.t(), Some(l), p.verbatim())),
                esc(&lang_label(l))
            ));
        }
        h.push_str("</div>");
    }
    if sites_shown {
        let cur = current_operator(&q, "site");
        h.push_str(r#"<h3>Sito</h3><div class="facet">"#);
        if cur.is_some() {
            h.push_str(&format!(r#"<a href="{}">Tutti i siti</a><span></span>"#, esc(&p.same(&without_operator(&q, "site")))));
        }
        for (s, n) in &res.facet_sites {
            let on = cur.as_deref() == Some(s.as_str());
            h.push_str(&format!(
                r#"<a{} href="{}">{}</a><span>{n}</span>"#,
                if on { r#" class="on""# } else { "" },
                esc(&p.same(&with_operator(&q, "site", s))),
                esc(s.trim_start_matches("www."))
            ));
        }
        h.push_str("</div>");
    }
    h.push_str("</div></aside>");
    h
}

fn result_list(p: &Params, prefs: &Prefs, res: &Results) -> String {
    let q = p.q();
    let target = if prefs.new_tab { r#" target="_blank" rel="noopener""# } else { "" };
    let mut r = String::new();
    for h in &res.hits {
        let mut path = String::new();
        for c in &h.crumbs {
            path.push_str(&format!(" › {}", esc(c)));
        }
        let lang = if h.lang.is_empty() {
            String::new()
        } else {
            format!(r#"<span class="lang" title="{}">{}</span>"#, esc(&capitalize(lang_name(&h.lang))), esc(&h.lang))
        };
        let site_q = if q.trim().is_empty() { format!("site:{}", h.host) } else { with_operator(&q, "site", &h.host) };
        let cache = if q.trim().is_empty() { format!("/cache?id={}", h.id) } else { format!("/cache?id={}&q={}", h.id, enc(&q)) };
        let menu = format!(
            r#"<details class="dd more"><summary aria-label="Altre opzioni per questo risultato">⋮</summary><div class="menu"><a href="{}">Copia cache</a><a href="/search?simili={}">Pagine simili</a><a href="{}">Altri risultati da {}</a></div></details>"#,
            esc(&cache),
            h.id,
            esc(&p.same(&site_q)),
            esc(h.host.trim_start_matches("www."))
        );
        let date = h.published.map(|t| format!(r#"<span class="date">{}</span> — "#, fmt_date(t))).unwrap_or_default();
        r.push_str(&format!(
            r#"<article class="hit"><div class="crumb">{}<span class="path"><span class="host">{}</span>{path}</span>{lang}{menu}</div><h3><a href="{}"{target}>{}</a></h3><p class="snip">{date}{}</p></article>"#,
            monogram(&h.host),
            esc(h.host.trim_start_matches("www.")),
            esc(&h.url),
            esc(&h.title),
            h.snippet_html
        ));
    }
    r
}

fn pager(res: &Results, link: &dyn Fn(usize) -> String) -> String {
    if res.pages <= 1 {
        return String::new();
    }
    let mut r = String::from(r#"<nav class="pager" aria-label="Pagine dei risultati">"#);
    let a = |n: usize, label: &str| format!(r#"<a href="{}">{label}</a>"#, esc(&link(n)));
    if res.page > 1 {
        r.push_str(&a(res.page - 1, "‹ Indietro"));
    }
    let lo = res.page.saturating_sub(4).max(1);
    let hi = (lo + 9).min(res.pages);
    for n in lo..=hi {
        if n == res.page {
            r.push_str(&format!(r#"<span class="cur" aria-current="page">{n}</span>"#));
        } else {
            r.push_str(&a(n, &n.to_string()));
        }
    }
    if res.page < res.pages {
        r.push_str(&a(res.page + 1, "Avanti ›"));
    }
    r.push_str("</nav>");
    r
}

fn meta_line(res: &Results) -> String {
    if res.total == 0 {
        return String::new();
    }
    let label = if res.total == 1 { "risultato" } else { "risultati" };
    let secs = format!("{:.3}", res.took_ms / 1000.0).replace('.', ",");
    let pg = if res.page > 1 { format!(", pagina {}", res.page) } else { String::new() };
    format!(r#"<p class="meta">Circa {} {label} in {secs} secondi{pg}</p>"#, fmt_int(res.total as u64))
}

async fn search(State(e): State<Arc<Engine>>, headers: HeaderMap, Query(p): Query<Params>) -> Response {
    let prefs = Prefs::from_headers(&headers);
    if let Some(id) = p.simili {
        return similar_page(e, prefs, p, id).await;
    }
    let q = p.q();
    if q.trim().is_empty() {
        return Redirect::to("/").into_response();
    }
    let opts = options(&p, &prefs);
    let (e2, q2) = (e.clone(), q.clone());
    let res = match tokio::task::spawn_blocking(move || e2.search(&q2, &opts)).await {
        Ok(Ok(r)) => r,
        Ok(Err(err)) => return error_page(&prefs, &err.to_string()),
        Err(err) => return error_page(&prefs, &err.to_string()),
    };

    let mut r = meta_line(&res);
    if let Some(s) = &res.suggestion {
        r.push_str(&format!(r#"<p class="note spell">Forse cercavi: <a href="{}">{}</a></p>"#, esc(&p.same(s)), esc(s)));
    }
    if res.partial {
        r.push_str(r#"<p class="note warn">Nessuna pagina contiene tutte le parole cercate. Ecco quelle che ne contengono alcune.</p>"#);
    }
    if res.hits.is_empty() {
        let mut tips = String::from("<li>Controlla l'ortografia.</li><li>Prova parole diverse o più generiche.</li><li>Usa meno parole.</li>");
        if p.t().is_some() || p.lr().is_some() || p.verbatim() {
            tips.push_str(&format!(r#"<li><a href="{}">Togli i filtri degli Strumenti</a>.</li>"#, esc(&p.url(&q, None, None, false))));
        }
        r.push_str(&format!(r#"<div class="empty"><p>Nessuna pagina corrisponde a <b>{}</b>.</p><ul>{tips}</ul></div>"#, esc(&q)));
    }
    r.push_str(&result_list(&p, &prefs, &res));
    if !res.related.is_empty() {
        r.push_str(r#"<section class="related"><h2>Ricerche correlate</h2><div>"#);
        for rel in &res.related {
            let extra = rel.strip_prefix(q.trim()).unwrap_or(rel).trim();
            r.push_str(&format!(
                r#"<a href="{}">{SEARCH_ICON}<span>{} <b>{}</b></span></a>"#,
                esc(&p.same(rel)),
                esc(q.trim()),
                esc(extra)
            ));
        }
        r.push_str("</div></section>");
    }
    let p2 = p.clone();
    r.push_str(&pager(&res, &move |n| format!("{}&p={n}", p2.same(&p2.q()))));

    let body = format!(
        r#"{}<div class="wrap layout"><main class="res">{r}</main>{}</div>{}"#,
        header(&p, &tools_bar(&p, &e, Some(&res))),
        facets_panel(&p, &res),
        footer()
    );
    page(&format!("{q} · Scandaglio"), &prefs, &body, "").into_response()
}

async fn similar_page(e: Arc<Engine>, prefs: Prefs, p: Params, id: u64) -> Response {
    let opts = options(&p, &prefs);
    let e2 = e.clone();
    let found = match tokio::task::spawn_blocking(move || e2.similar(id, &opts)).await {
        Ok(Ok(r)) => r,
        Ok(Err(err)) => return error_page(&prefs, &err.to_string()),
        Err(err) => return error_page(&prefs, &err.to_string()),
    };
    let Some((title, res)) = found else {
        return error_page(&prefs, "Questa pagina non è più nell'indice.");
    };
    let mut r = format!(r#"<p class="simhead">Pagine simili a <b>{}</b></p>"#, esc(&title));
    r.push_str(&meta_line(&res));
    if res.hits.is_empty() {
        r.push_str(r#"<div class="empty"><p>Nessuna pagina abbastanza simile nell'indice.</p></div>"#);
    }
    r.push_str(&result_list(&p, &prefs, &res));
    r.push_str(&pager(&res, &move |n| format!("/search?simili={id}&p={n}")));
    let body = format!(
        r#"{}<div class="wrap layout"><main class="res">{r}</main></div>{}"#,
        simple_header(),
        footer()
    );
    page(&format!("Pagine simili a {title} · Scandaglio"), &prefs, &body, "").into_response()
}

async fn lucky(State(e): State<Arc<Engine>>, headers: HeaderMap, Query(p): Query<Params>) -> Response {
    let prefs = Prefs::from_headers(&headers);
    let q = p.q();
    if q.trim().is_empty() {
        return Redirect::to("/").into_response();
    }
    let opts = options(&p, &prefs);
    let q2 = q.clone();
    match tokio::task::spawn_blocking(move || e.search(&q2, &opts)).await {
        Ok(Ok(r)) if !r.hits.is_empty() => Redirect::to(&r.hits[0].url).into_response(),
        _ => Redirect::to(&p.same(&q)).into_response(),
    }
}

#[derive(Deserialize)]
struct SuggestParams {
    q: Option<String>,
}

async fn suggest(State(e): State<Arc<Engine>>, Query(s): Query<SuggestParams>) -> Json<Vec<String>> {
    let q = s.q.unwrap_or_default();
    if q.len() > 200 {
        return Json(vec![]);
    }
    Json(e.complete(&q))
}

#[derive(Deserialize)]
struct CacheParams {
    id: u64,
    q: Option<String>,
}

/// Mette in evidenza nel testo le parole della ricerca.
fn highlight(e: &Engine, text: &str, terms: &[String]) -> String {
    if terms.is_empty() {
        return esc(text);
    }
    let mut out = String::with_capacity(text.len() + 64);
    for w in text.split_word_bounds() {
        let hit = w.chars().any(char::is_alphanumeric) && e.tokens(w).iter().any(|t| terms.contains(t));
        if hit {
            out.push_str(&format!("<mark>{}</mark>", esc(w)));
        } else {
            out.push_str(&esc(w));
        }
    }
    out
}

async fn cache(State(e): State<Arc<Engine>>, headers: HeaderMap, Query(c): Query<CacheParams>) -> Response {
    let prefs = Prefs::from_headers(&headers);
    let e2 = e.clone();
    let doc = match tokio::task::spawn_blocking(move || e2.cached(c.id)).await {
        Ok(Ok(Some(d))) => d,
        Ok(Ok(None)) => return error_page(&prefs, "Questa pagina non è più nell'indice."),
        Ok(Err(err)) => return error_page(&prefs, &err.to_string()),
        Err(err) => return error_page(&prefs, &err.to_string()),
    };
    let q = c.q.unwrap_or_default();
    let pq = crate::search::ParsedQuery::parse(&q);
    let terms: Vec<String> = pq.words().iter().flat_map(|w| e.tokens(w)).collect();
    let mut paras = String::new();
    for line in doc.body.lines().take(4000) {
        paras.push_str(&format!("<p>{}</p>", highlight(&e, line, &terms)));
    }
    let published = doc.published.map(|t| format!(" Pubblicata il {}.", fmt_date(t))).unwrap_or_default();
    let words_note = if terms.is_empty() {
        String::new()
    } else {
        format!("<p>Le parole cercate sono evidenziate: {}.</p>", esc(&pq.words().join(", ")))
    };
    let body = format!(
        r#"{}<div class="cachebar"><div class="wrap"><p>Questa è la copia del testo di <a href="{}">{}</a> archiviata da Scandaglio il {}.{published} La pagina attuale potrebbe essere cambiata.</p>{words_note}</div></div>
<article class="wrap cachetext" lang="{}"><h1>{}</h1>{paras}</article>{}"#,
        simple_header(),
        esc(&doc.url),
        esc(&doc.url),
        fmt_date(doc.fetched),
        esc(&doc.lang),
        esc(&doc.title),
        footer()
    );
    page(&format!("Copia cache: {} · Scandaglio", doc.title), &prefs, &body, "").into_response()
}

fn error_page(prefs: &Prefs, msg: &str) -> Response {
    let body = format!(
        r#"{}<div class="wrap doc"><h1>Qualcosa è andato storto</h1><p>{}</p><p><a href="/">Torna alla pagina iniziale</a></p></div>{}"#,
        simple_header(),
        esc(msg),
        footer()
    );
    page("Errore · Scandaglio", prefs, &body, "").into_response()
}

async fn api(State(e): State<Arc<Engine>>, headers: HeaderMap, Query(p): Query<Params>) -> Response {
    let prefs = Prefs::from_headers(&headers);
    let opts = options(&p, &prefs);
    let q = p.q();
    match tokio::task::spawn_blocking(move || e.search(&q, &opts)).await {
        Ok(Ok(r)) => Json(r).into_response(),
        _ => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "errore").into_response(),
    }
}

// ---------------------------------------------------------------- ricerca avanzata

#[derive(Deserialize, Default)]
struct Advanced {
    tutte: Option<String>,
    esatta: Option<String>,
    qualsiasi: Option<String>,
    nessuna: Option<String>,
    sito: Option<String>,
    dove: Option<String>,
    lr: Option<String>,
    t: Option<String>,
}

fn lang_options(e: &Engine, selected: Option<&str>, any_label: &str) -> String {
    let mut o = format!(r#"<option value="">{}</option>"#, esc(any_label));
    for (l, n) in e.stats().langs.iter().filter(|(l, n)| !l.is_empty() && *n >= 3).take(40) {
        o.push_str(&format!(
            r#"<option value="{}"{}>{} · {} pagine</option>"#,
            esc(l),
            if Some(l.as_str()) == selected { " selected" } else { "" },
            esc(&lang_label(l)),
            fmt_int(*n as u64)
        ));
    }
    o
}

async fn advanced(State(e): State<Arc<Engine>>, headers: HeaderMap) -> Html<String> {
    let prefs = Prefs::from_headers(&headers);
    let mut periods = String::from(r#"<option value="">In qualsiasi momento</option>"#);
    for (k, l, _) in PERIODS {
        periods.push_str(&format!(r#"<option value="{k}">{l}</option>"#));
    }
    let field = |id: &str, label: &str, hint: &str| {
        format!(r#"<label for="{id}">{label}</label><input type="text" id="{id}" name="{id}" autocomplete="off"><span class="hint">{hint}</span>"#)
    };
    let body = format!(
        r#"{}<div class="wrap doc"><h1>Ricerca avanzata</h1>
<form class="form" action="/avanzata/cerca" method="get">
<h2>Trova pagine con</h2>
{}{}{}{}
<h2>Poi restringi i risultati per</h2>
<label for="lr">Lingua</label><select id="lr" name="lr">{}</select><span class="hint">Pagine scritte nella lingua scelta.</span>
<label for="t">Data di pubblicazione</label><select id="t" name="t">{periods}</select><span class="hint">Solo pagine che dichiarano una data ({} su {}).</span>
{}
<label for="dove">Termini che compaiono</label><select id="dove" name="dove"><option value="">ovunque nella pagina</option><option value="title">nel titolo della pagina</option><option value="text">nel testo della pagina</option><option value="url">nell'indirizzo della pagina</option></select><span class="hint">Dove cercare le parole.</span>
<div class="actions"><button class="btn primary" type="submit">Ricerca avanzata</button><a class="btn" href="/aiuto">Operatori da scrivere direttamente</a></div>
</form></div>{}"#,
        simple_header(),
        field("tutte", "tutte queste parole:", "Scrivi le parole importanti: <code>pomodori ciliegino</code>"),
        field("esatta", "questa esatta parola o frase:", "Tra virgolette: <code>\"pomodori ciliegino\"</code>"),
        field("qualsiasi", "una qualsiasi di queste parole:", "OR tra le parole: <code>piccole OR standard</code>"),
        field("nessuna", "nessuna di queste parole:", "Un trattino davanti: <code>-roditori -\"Jack Russell\"</code>"),
        lang_options(&e, None, "Qualsiasi lingua"),
        fmt_int(e.stats().dated),
        fmt_int(e.stats().docs),
        field("sito", "sito o dominio:", "Per esempio <code>wikipedia.org</code> o <code>it.wikipedia.org</code>"),
        footer()
    );
    page("Ricerca avanzata · Scandaglio", &prefs, &body, "")
}

fn build_advanced_query(a: &Advanced) -> String {
    let mut parts: Vec<String> = Vec::new();
    match a.dove.as_deref() {
        Some("title") => parts.push("allintitle:".into()),
        Some("text") => parts.push("allintext:".into()),
        Some("url") => parts.push("allinurl:".into()),
        _ => {}
    }
    let clean = |s: &Option<String>| s.as_deref().unwrap_or("").replace('"', " ").trim().to_string();
    let tutte = clean(&a.tutte);
    if !tutte.is_empty() {
        parts.push(tutte);
    }
    let esatta = clean(&a.esatta);
    if !esatta.is_empty() {
        parts.push(format!("\"{esatta}\""));
    }
    let any: Vec<String> = clean(&a.qualsiasi).split_whitespace().filter(|w| *w != "OR").map(String::from).collect();
    if !any.is_empty() {
        parts.push(any.join(" OR "));
    }
    for w in clean(&a.nessuna).split_whitespace() {
        parts.push(format!("-{}", w.trim_start_matches('-')));
    }
    let sito = clean(&a.sito);
    if !sito.is_empty() {
        parts.push(format!("site:{sito}"));
    }
    parts.join(" ")
}

async fn advanced_go(Query(a): Query<Advanced>) -> Redirect {
    let q = build_advanced_query(&a);
    if q.trim().is_empty() || q.trim().starts_with("allin") && q.split_whitespace().count() == 1 {
        return Redirect::to("/avanzata");
    }
    let p = Params::default();
    let t = a.t.as_deref().filter(|t| PERIODS.iter().any(|(k, _, _)| k == t));
    let lr = a.lr.as_deref().filter(|l| !l.is_empty());
    Redirect::to(&p.url(&q, t, lr, false))
}

// ---------------------------------------------------------------- impostazioni

#[derive(Deserialize)]
struct SettingsQuery {
    salvate: Option<String>,
}

async fn settings(State(e): State<Arc<Engine>>, headers: HeaderMap, Query(sq): Query<SettingsQuery>) -> Html<String> {
    let prefs = Prefs::from_headers(&headers);
    let mut per_page = String::new();
    for n in [10, 20, 30, 50] {
        per_page.push_str(&format!(
            r#"<label><input type="radio" name="n" value="{n}"{}>{n}</label>"#,
            if prefs.per_page == n { " checked" } else { "" }
        ));
    }
    let check = |name: &str, on: bool, label: &str| {
        format!(r#"<label><input type="checkbox" name="{name}" value="1"{}>{label}</label>"#, if on { " checked" } else { "" })
    };
    let saved = if sq.salvate.is_some() { r#"<p class="saved" role="status">Impostazioni salvate.</p>"# } else { "" };
    let body = format!(
        r#"{}<div class="wrap doc"><h1>Impostazioni</h1>{saved}
<form class="form" action="/impostazioni/salva" method="get">
<h2>Risultati</h2>
<span><b>Risultati per pagina</b></span><div class="choices">{per_page}</div><span class="hint">Più risultati per pagina, meno clic.</span>
<span><b>Dove aprire i risultati</b></span><div class="choices">{}</div><span class="hint">Ogni risultato in una nuova scheda del browser.</span>
<label for="lang">Lingua da favorire</label><select id="lang" name="lang">{}</select><span class="hint">Le pagine in questa lingua salgono nell'ordinamento; le altre restano.</span>
<h2>Ricerca</h2>
<span><b>Suggerimenti</b></span><div class="choices">{}</div><span class="hint">Completa le parole mentre scrivi.</span>
<div class="actions"><button class="btn primary" type="submit">Salva</button><a class="btn" href="/">Annulla</a></div>
</form>
<p class="hint">Le impostazioni restano solo in un cookie di questo browser: il server non le registra.</p></div>{}"#,
        simple_header(),
        check("tab", prefs.new_tab, "Apri in una nuova scheda"),
        lang_options(&e, prefs.lang.as_deref(), "Nessuna preferenza"),
        check("ac", prefs.autocomplete, "Mostra suggerimenti durante la digitazione"),
        footer()
    );
    page("Impostazioni · Scandaglio", &prefs, &body, "")
}

#[derive(Deserialize)]
struct SaveSettings {
    n: Option<usize>,
    tab: Option<String>,
    lang: Option<String>,
    ac: Option<String>,
}

async fn settings_save(Query(s): Query<SaveSettings>) -> Response {
    let prefs = Prefs {
        per_page: match s.n {
            Some(n @ (10 | 20 | 30 | 50)) => n,
            _ => 10,
        },
        new_tab: s.tab.as_deref() == Some("1"),
        lang: s.lang.filter(|l| !l.is_empty() && l.len() <= 8 && l.chars().all(|c| c.is_ascii_alphabetic())),
        autocomplete: s.ac.as_deref() == Some("1"),
    };
    ([(header::SET_COOKIE, prefs.to_cookie())], Redirect::to("/impostazioni?salvate=1")).into_response()
}

// ---------------------------------------------------------------- statistiche e guida

async fn stats(State(e): State<Arc<Engine>>, headers: HeaderMap) -> Html<String> {
    let prefs = Prefs::from_headers(&headers);
    let s = e.stats();
    let max = s.langs.first().map(|(_, n)| *n).unwrap_or(1).max(1) as f64;
    let mut bars = String::new();
    for (i, (l, n)) in s.langs.iter().enumerate().take(40) {
        let name = if l.is_empty() { "non riconosciuta".to_string() } else { lang_label(l) };
        let pct = (*n as f64 / max * 100.0).max(0.6);
        let link = if l.is_empty() { esc(&name) } else { format!(r#"<a href="/search?q=lang:{}">{}</a>"#, enc(l), esc(&name)) };
        bars.push_str(&format!(
            r#"<div>{link}</div><div class="bar{}" style="width:{pct:.1}%"></div><div class="n">{}</div>"#,
            if i == 0 { " lead" } else { "" },
            fmt_int(*n as u64)
        ));
    }
    let rest = s.langs.len().saturating_sub(40);
    let rest_note = if rest > 0 { format!("<p>Altre {rest} lingue con meno pagine.</p>") } else { String::new() };
    let lead = s
        .langs
        .first()
        .map(|(l, n)| {
            let share = *n as f64 / s.docs.max(1) as f64 * 100.0;
            format!("{} copre il {:.0}% delle pagine", capitalize(lang_name(l)), share)
        })
        .unwrap_or_default();
    let body = format!(
        r#"{}<div class="wrap doc"><h1>{} pagine in {} lingue</h1>
<div class="figs"><div><b>{}</b><span>pagine indicizzate</span></div><div><b>{}</b><span>siti</span></div><div><b>{}</b><span>con data di pubblicazione</span></div><div><b>{}</b><span>parole nel vocabolario</span></div></div>
<h2>Pagine per lingua: {}</h2><div class="bars">{bars}</div>{rest_note}</div>{}"#,
        simple_header(),
        fmt_int(s.docs),
        s.langs.iter().filter(|(l, _)| !l.is_empty()).count(),
        fmt_int(s.docs),
        fmt_int(s.hosts as u64),
        fmt_int(s.dated),
        fmt_int(s.vocabulary as u64),
        esc(&lead),
        footer()
    );
    page("Statistiche · Scandaglio", &prefs, &body, "")
}

async fn help(headers: HeaderMap) -> Html<String> {
    let prefs = Prefs::from_headers(&headers);
    let rows = [
        ("gatto nero", "Pagine che contengono tutte le parole, in qualunque punto."),
        ("\"gatto nero\"", "La frase esatta."),
        ("gatto OR cane", "Almeno una delle parole (anche con |)."),
        ("gatto -cane", "Esclude le pagine che contengono «cane»."),
        ("intitle:gatto", "La parola deve comparire nel titolo; intitle:\"gatto nero\" per una frase."),
        ("allintitle: gatto nero", "Tutte le parole che seguono nel titolo."),
        ("inurl:wiki", "La parola deve comparire nell'indirizzo (anche allinurl:)."),
        ("intext:gatto", "La parola deve comparire nel testo della pagina (anche allintext:)."),
        ("gatto site:wikipedia.org", "Solo pagine di un sito, sottodomini compresi."),
        ("gatto lang:it", "Solo pagine in una lingua, con il codice a due lettere (it, en, de, ja…)."),
        ("gatto after:2024-01-01", "Pubblicate da quella data in poi; vale anche after:2024 o after:2024-06."),
        ("gatto before:2025", "Pubblicate prima di quella data."),
    ];
    let mut dl = String::new();
    for (q, d) in rows {
        dl.push_str(&format!(r#"<dt><a href="/search?q={}">{}</a></dt><dd>{}</dd>"#, enc(q), esc(q), esc(d)));
    }
    let body = format!(
        r#"{}<div class="wrap doc"><h1>Come cercare</h1><dl class="ops">{dl}</dl>
<h2>Strumenti</h2>
<p>Sotto la casella di ricerca, nella pagina dei risultati: <b>data</b> (ultima ora, 24 ore, settimana, mese, anno), <b>lingua</b> e <b>alla lettera</b>, che cerca le parole esattamente come le scrivi, senza forme flesse né correzioni. Il filtro per data considera solo le pagine che dichiarano quando sono state pubblicate. Per combinare tutto con un modulo c'è la <a href="/avanzata">Ricerca avanzata</a>.</p>
<p>Il menu <b>⋮</b> accanto a ogni risultato offre la <b>copia cache</b> (il testo archiviato, con le parole cercate evidenziate), le <b>pagine simili</b> e gli altri risultati dello stesso sito. <b>Mi sento fortunato</b>, nella pagina iniziale, apre direttamente il primo risultato.</p>
<h2>Come sono ordinati i risultati</h2>
<p>Ogni pagina riceve un punteggio di pertinenza (BM25) separato per titolo, intestazioni, indirizzo, descrizione, testo e parole dei link che la citano: il titolo e i link pesano di più. Il punteggio è poi corretto dall'importanza della pagina nel grafo dei link (PageRank), dalla profondità dell'indirizzo e, se l'hai scelta nelle <a href="/impostazioni">Impostazioni</a>, dalla lingua da favorire. Ogni sito compare al massimo due volte in cima, così i risultati restano vari.</p>
<h2>Lingue</h2>
<p>Maiuscole e accenti non contano. Per 18 lingue la ricerca trova anche le forme flesse: «gatti» trova «gatto». Cinese e giapponese sono cercati per sequenze di ideogrammi. Se nessuna pagina contiene tutte le parole, compaiono quelle che ne contengono alcune; se una parola sembra scritta male, compare «Forse cercavi».</p>
</div>{}"#,
        simple_header(),
        footer()
    );
    page("Come cercare · Scandaglio", &prefs, &body, "")
}

pub async fn serve(engine: Arc<Engine>, addr: &str) -> Result<()> {
    let app = Router::new()
        .route("/", get(home))
        .route("/search", get(search))
        .route("/fortunato", get(lucky))
        .route("/suggest", get(suggest))
        .route("/cache", get(cache))
        .route("/avanzata", get(advanced))
        .route("/avanzata/cerca", get(advanced_go))
        .route("/impostazioni", get(settings))
        .route("/impostazioni/salva", get(settings_save))
        .route("/api/search", get(api))
        .route("/stats", get(stats))
        .route("/aiuto", get(help))
        .with_state(engine);
    let listener = tokio::net::TcpListener::bind(addr).await?;
    tracing::info!("Scandaglio in ascolto su http://{addr}");
    axum::serve(listener, app).await?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operatori() {
        assert_eq!(with_operator("gatto lang:en", "lang", "it"), "gatto lang:it");
        assert_eq!(without_operator("gatto site:x.it", "site"), "gatto");
        assert_eq!(fmt_int(1234567), "1.234.567");
        assert_eq!(esc("<a href=\"x\">"), "&lt;a href=&quot;x&quot;&gt;");
    }

    #[test]
    fn avanzata() {
        let a = Advanced {
            tutte: Some("pomodori ciliegino".into()),
            esatta: Some("orto urbano".into()),
            qualsiasi: Some("vaso balcone".into()),
            nessuna: Some("serra -pesticidi".into()),
            sito: Some("wikipedia.org".into()),
            dove: Some("title".into()),
            ..Default::default()
        };
        assert_eq!(
            build_advanced_query(&a),
            "allintitle: pomodori ciliegino \"orto urbano\" vaso OR balcone -serra -pesticidi site:wikipedia.org"
        );
    }

    #[test]
    fn preferenze() {
        let p = Prefs { per_page: 30, new_tab: true, lang: Some("it".into()), autocomplete: false };
        let cookie = p.to_cookie();
        let value = cookie.split(';').next().unwrap();
        let mut h = HeaderMap::new();
        h.insert(header::COOKIE, format!("altro=1; {value}").parse().unwrap());
        let back = Prefs::from_headers(&h);
        assert_eq!((back.per_page, back.new_tab, back.lang.as_deref(), back.autocomplete), (30, true, Some("it"), false));
    }
}
