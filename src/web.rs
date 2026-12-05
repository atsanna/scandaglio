//! Server web: pagina iniziale, risultati, API JSON, statistiche, guida.
//! Nessuna risorsa esterna (font, script, icone): chi cerca non viene
//! tracciato da terzi.

use crate::search::{Engine, Results};
use crate::text::lang_name;
use anyhow::Result;
use axum::extract::{Query, State};
use axum::response::{Html, IntoResponse, Json, Redirect, Response};
use axum::routing::get;
use axum::Router;
use serde::Deserialize;
use std::sync::Arc;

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

/// Monogramma colorato al posto della favicon (che andrebbe chiesta al sito).
fn monogram(host: &str) -> String {
    let name = host.trim_start_matches("www.");
    let initial = name.chars().next().map(|c| c.to_uppercase().to_string()).unwrap_or_default();
    let hue = crate::text::fnv64(name) % 360;
    format!(r#"<span class="mono" style="--h:{hue}" aria-hidden="true">{}</span>"#, esc(&initial))
}

const CSS: &str = r#"
/* VOICE everyday: a tool used many times a day, calm and exact
   IDEA a nautical chart: the sounding line measures the depth of the web
   PICTURE home: full-width chart with isobaths, soundings and a lead line dropping from the search box
   COLOUR white sea, chart blues for the shallows, navy ink, chart magenta as the only accent; night chart in dark
   TYPE system sans for the interface, italic serif for soundings as on real charts (no external fonts)
   LAYOUT home: chart band 60% of the screen with the search box, operators and figures below;
          results: slim header with chart pattern, column of results + "Affina" panel; phone: one column */
:root{color-scheme:light dark;
--bg:light-dark(#ffffff,#0a1322);--ink:light-dark(#0d1f33,#e2e9f2);--muted:light-dark(#4d6074,#97a8bb);
--line:light-dark(#d7e0ea,#22344d);--sea1:light-dark(#a9d4f2,#13375c);--sea2:light-dark(#cfe7f8,#0f2b49);
--sea3:light-dark(#eaf5fd,#0c2038);--land:light-dark(#efe1bb,#2b2617);--coast:light-dark(#8a7a4f,#6f6545);
--iso:light-dark(#6f9cc4,#3d6a98);--mag:light-dark(#b0127a,#f36cc3);--link:light-dark(#1a4db5,#93b9ff);
--visited:light-dark(#673aa6,#c9a2ff);--field:light-dark(#ffffff,#101c2e);--chip:light-dark(#eef3f8,#16263c)}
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
form.search{display:flex;align-items:stretch;width:100%;background:var(--field);border:1px solid color-mix(in srgb,var(--ink) 28%,transparent);border-radius:12px;overflow:hidden;transition:box-shadow .15s,border-color .15s}
form.search:focus-within{border-color:var(--mag);box-shadow:0 0 0 3px color-mix(in srgb,var(--mag) 18%,transparent)}
form.search input{flex:1;border:0;background:transparent;color:var(--ink);font:inherit;font-size:17px;padding:13px 18px;outline:none}
form.search button{display:flex;align-items:center;gap:8px;border:0;border-left:1px solid var(--line);background:transparent;color:var(--ink);font:inherit;font-weight:600;padding:0 18px;cursor:pointer}
form.search button:hover{background:var(--chip)}
form.search button svg{width:18px;height:18px;stroke:currentColor;fill:none;stroke-width:2}
/* home */
.sea{position:relative;min-height:clamp(440px,62svh,660px);background:var(--sea3);overflow:hidden;border-bottom:1px solid var(--line)}
.sea>svg{position:absolute;inset:0;width:100%;height:100%}
.sea svg text{paint-order:stroke;stroke:var(--sea3);stroke-width:4px;font-family:"Iowan Old Style","Palatino Linotype",Palatino,Georgia,serif;font-style:italic}
.hero{position:relative;display:flex;flex-direction:column;align-items:center;padding:clamp(64px,13svh,140px) 16px 0;max-width:700px;margin:0 auto}
.hero .brand{font-size:clamp(44px,8vw,68px)}
.hero p{margin:12px 0 26px;color:var(--muted);font-size:17px;text-align:center}
.hero form.search{box-shadow:0 2px 10px rgba(13,31,51,.10)}
.below{padding-block:clamp(28px,4vw,52px)}
.below .grid{display:grid;grid-template-columns:minmax(0,1.5fr) minmax(0,1fr);gap:clamp(24px,4vw,64px)}
.below h2{font-size:22px;letter-spacing:-.015em;margin:0 0 14px}
.ops{display:grid;grid-template-columns:max-content 1fr;gap:0 20px;margin:0}
.ops dt,.ops dd{margin:0;padding:9px 0;border-top:1px solid var(--line)}
.ops dt a{font-family:ui-monospace,"SF Mono",Menlo,Consolas,monospace;font-size:14px;background:var(--chip);color:var(--ink);padding:2px 7px;border-radius:5px}
.ops dd{color:var(--muted)}
.figs{display:grid;grid-template-columns:repeat(auto-fit,minmax(8.5em,1fr));gap:18px;margin:0}
.figs div{border-top:2px solid var(--ink);padding-top:8px}
.figs b{display:block;font-size:clamp(26px,3.4vw,34px);letter-spacing:-.02em;line-height:1.1;font-variant-numeric:tabular-nums;white-space:nowrap}
.figs span{color:var(--muted);font-size:14px}
.below .note{color:var(--muted);font-size:14px;margin:18px 0 0}
footer{border-top:1px solid var(--line);color:var(--muted);font-size:14px;padding-block:18px}
footer .wrap{display:flex;flex-wrap:wrap;gap:6px 22px}
footer a{color:var(--muted)}
/* results */
.top{background:var(--sea3);border-bottom:1px solid var(--line);background-image:url("data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' width='240' height='64'%3E%3Cg fill='none' stroke='%236f9cc4' stroke-opacity='.35'%3E%3Cpath d='M0 14c40-9 80 9 120 0s80 9 120 0'/%3E%3Cpath d='M0 34c40-9 80 9 120 0s80 9 120 0' stroke-dasharray='5 4'/%3E%3Cpath d='M0 54c40-9 80 9 120 0s80 9 120 0'/%3E%3C/g%3E%3C/svg%3E")}
.top .wrap{display:grid;grid-template-columns:170px minmax(0,640px);align-items:center;gap:24px;padding-block:16px}
.top .brand{font-size:27px}
.layout{display:grid;grid-template-columns:170px minmax(0,640px) minmax(0,280px);gap:24px 24px;padding-block:6px 40px}
.layout>.res{grid-column:2}
.layout>aside{grid-column:3}
.meta{color:var(--muted);font-size:14px;margin:14px 0 18px;font-variant-numeric:tabular-nums}
.note{margin:0 0 18px}
.note.spell a{font-weight:650}
.note.warn{color:var(--muted);border-left:3px solid var(--sea1);padding:2px 0 2px 12px}
.hit{margin:0 0 28px}
.crumb{display:flex;align-items:center;gap:8px;font-size:14px;color:var(--muted);line-height:1.3}
.crumb .path{overflow:hidden;white-space:nowrap;text-overflow:ellipsis}
.crumb .host{color:var(--ink)}
.mono{flex:none;display:grid;place-items:center;width:26px;height:26px;border-radius:50%;background:hsl(var(--h) 42% 44%);color:#fff;font-size:13px;font-weight:700}
.lang{flex:none;font-size:12px;font-weight:600;color:var(--muted);background:var(--chip);border-radius:4px;padding:1px 6px}
.hit h3{margin:6px 0 4px;font-size:20px;font-weight:500;line-height:1.3;letter-spacing:-.01em}
.hit h3 a:visited{color:var(--visited)}
.snip{margin:0;font-size:15px;line-height:1.55;overflow-wrap:anywhere}
.snip b{font-weight:650;color:var(--ink)}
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
/* stats and help */
.doc{padding-block:28px 48px}
.doc h1{font-size:clamp(30px,4vw,40px);letter-spacing:-.02em;line-height:1.1;margin:0 0 20px}
.doc h2{font-size:20px;margin:34px 0 12px}
.bars{display:grid;grid-template-columns:max-content minmax(0,1fr) max-content;gap:6px 14px;align-items:center;font-size:15px}
.bars .bar{height:14px;background:var(--sea1);border-radius:0 3px 3px 0}
.bars .bar.lead{background:var(--mag)}
.bars .n{font-variant-numeric:tabular-nums;color:var(--muted);text-align:right}
.doc p{max-width:68ch}
@media (max-width:1100px){.layout{grid-template-columns:minmax(0,640px) minmax(0,260px)}.layout>.res{grid-column:1}.layout>aside{grid-column:2}.top .wrap{grid-template-columns:auto minmax(0,640px)}}
@media (max-width:820px){.layout{grid-template-columns:minmax(0,1fr)}.layout>aside{grid-column:1}aside .panel{position:static}.below .grid{grid-template-columns:minmax(0,1fr)}}
@media (max-width:600px){.top .wrap{grid-template-columns:minmax(0,1fr);gap:10px;padding-block:12px}.top .brand{font-size:23px}form.search button span{display:none}.hit h3{font-size:18px}.ops{grid-template-columns:minmax(0,1fr)}.ops dd{border-top:0;padding-top:0}}
@media (prefers-reduced-motion:reduce){*{transition:none!important;animation:none!important}}
"#;

const BRAND_SVG: &str = r#"<svg viewBox="0 0 20 32" aria-hidden="true"><line class="cord" x1="10" y1="0" x2="10" y2="13"/><path class="bob" d="M6 13h8l3 15a4 4 0 0 1-4 4H7a4 4 0 0 1-4-4z"/></svg>"#;
const SEARCH_ICON: &str = r#"<svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="10.5" cy="10.5" r="6.5"/><path d="M15.5 15.5 21 21"/></svg>"#;

fn brand() -> String {
    format!(r#"<a class="brand" href="/" aria-label="Scandaglio, pagina iniziale">{BRAND_SVG}Scandaglio</a>"#)
}

fn page(title: &str, body: &str, script: &str) -> Html<String> {
    Html(format!(
        r#"<!DOCTYPE html><html lang="it"><head><meta charset="utf-8">
<meta name="viewport" content="width=device-width,initial-scale=1">
<meta name="color-scheme" content="light dark">
<title>{}</title><style>{CSS}</style></head><body>{body}{script}</body></html>"#,
        esc(title)
    ))
}

fn search_form(q: &str, autofocus: bool) -> String {
    format!(
        r#"<form class="search" action="/search" method="get" role="search">
<input id="q" name="q" type="search" value="{}" aria-label="Cerca nel web" placeholder="Cerca nel web" autocomplete="off" enterkeyhint="search"{}>
<button type="submit" aria-label="Cerca">{SEARCH_ICON}<span>Cerca</span></button></form>"#,
        esc(q),
        if autofocus { " autofocus" } else { "" }
    )
}

fn footer() -> String {
    r#"<footer><div class="wrap"><a href="/">Scandaglio</a><a href="/aiuto">Come cercare</a><a href="/stats">Statistiche dell'indice</a><a href="/api/search?q=esempio">API JSON</a><span>Nessun tracciamento, nessuna risorsa esterna</span></div></footer>"#.to_string()
}

fn header(q: &str) -> String {
    format!(r#"<header class="top"><div class="wrap">{}{}</div></header>"#, brand(), search_form(q, false))
}

#[derive(Deserialize)]
struct Params {
    q: Option<String>,
    p: Option<usize>,
}

/// Disegno della carta nautica in cima alla pagina iniziale: isobate, aree di
/// fondale, scandagli sparsi e la sagola che scende dal campo di ricerca.
const HOME_SCRIPT: &str = r#"<script>{
const sea=document.getElementById('sea'),s=document.getElementById('chart'),form=sea.querySelector('form'),hero=sea.querySelector('.hero');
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
  const sr=sea.getBoundingClientRect(),hr=hero.getBoundingClientRect(),fr=form.getBoundingClientRect();
  const box={x0:hr.left-sr.left-30,x1:hr.right-sr.left+30,y0:hr.top-sr.top-10,y1:fr.bottom-sr.top+24};
  const fx=fr.left-sr.left+Math.min(64,fr.width*.12),fy=fr.bottom-sr.top;
  const lb=H-46;
  const clear=(x,y)=>!(x>box.x0&&x<box.x1&&y>box.y0&&y<box.y1)&&Math.abs(x-fx)>60&&!(x>fx-20&&x<fx+250&&y>lb-34&&y<lb+20);
  for(let k=1;k<n;k++){const w=waves[k];for(let i=0;i<3;i++){const x=W*(.12+.38*i)+rnd()*60;const y=yAt(w,x);
    if(clear(x,y)&&x<W-30)out+=`<text x="${x.toFixed(0)}" y="${(y+5).toFixed(0)}" font-size="13" fill="var(--iso)" text-anchor="middle">${depths[k]}</text>`}}
  const count=Math.round(W*H/9000);
  for(let i=0;i<count;i++){const x=12+rnd()*(W-24),y=12+rnd()*(H-24);let k=0;while(k<n-1&&y>yAt(waves[k+1],x))k++;
    if(k===0||!clear(x,y))continue;const lo=depths[k],hi=depths[Math.min(k+1,n-1)];const d=Math.round(lo+rnd()*(hi-lo));
    out+=`<text x="${x.toFixed(0)}" y="${y.toFixed(0)}" font-size="13" fill="var(--muted)" opacity=".75" text-anchor="middle">${d}</text>`}
  const bottom=H-46;
  if(bottom>fy+60){
    out+=`<line x1="${fx}" y1="${fy}" x2="${fx}" y2="${bottom-18}" stroke="var(--mag)" stroke-width="1.6"/>`;
    for(let y=fy+28;y<bottom-26;y+=28)out+=`<line x1="${fx-4}" y1="${y}" x2="${fx+4}" y2="${y}" stroke="var(--mag)" stroke-width="1.6"/>`;
    out+=`<path d="M${fx-4} ${bottom-18}h8l3.5 17a4 4 0 0 1-4 4.5h-7a4 4 0 0 1-4-4.5z" fill="var(--mag)"/>`;
    out+=`<text x="${fx+16}" y="${bottom}" font-size="15" fill="var(--mag)">${label}</text>`}
  s.setAttribute('viewBox',`0 0 ${W} ${H}`);s.innerHTML=out};
const ro=new ResizeObserver(draw);ro.observe(sea);
}</script>"#;

async fn home(State(e): State<Arc<Engine>>) -> Html<String> {
    let s = e.stats();
    let label = format!("{} pagine di profondità", fmt_int(s.docs));
    let example_lang = s.langs.first().map(|(l, _)| l.clone()).unwrap_or_else(|| "it".into());
    let ops = [
        ("roma impero", "pagine che contengono tutte le parole"),
        ("\"sistema solare\"", "la frase esatta, parola per parola"),
        ("linux -windows", "esclude le pagine che contengono una parola"),
        ("storia site:wikipedia.org", "solo da un sito, sottodomini compresi"),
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
    let body = format!(
        r#"<section class="sea" id="sea"><svg id="chart" data-label="{}" aria-hidden="true"></svg>
<div class="hero"><span class="brand" role="heading" aria-level="1">{BRAND_SVG}Scandaglio</span>
<p>Cerca nel web, in tutte le lingue.</p>{}</div></section>
<section class="below"><div class="wrap grid">
<div><h2>Come cercare</h2><dl class="ops">{ops_html}</dl></div>
<div><h2>L'indice oggi</h2><div class="figs">
<div><b>{}</b><span>pagine</span></div><div><b>{}</b><span>siti</span></div><div><b>{}</b><span>lingue</span></div></div>
<p class="note">I risultati sono ordinati per pertinenza del testo, importanza della pagina (PageRank) e parole dei link che la citano. Le forme flesse contano in 18 lingue. <a href="/stats">Statistiche complete</a></p></div>
</div></section>{}"#,
        esc(&label),
        search_form("", true),
        fmt_int(s.docs),
        fmt_int(s.hosts as u64),
        s.langs.iter().filter(|(l, _)| !l.is_empty()).count(),
        footer()
    );
    page("Scandaglio", &body, HOME_SCRIPT)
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

fn facets_panel(q: &str, res: &Results) -> String {
    if res.facet_langs.is_empty() && res.facet_sites.is_empty() {
        return String::new();
    }
    let mut h = String::from(r#"<aside><div class="panel"><h2>Affina</h2>"#);
    let mut block = |title: &str, key: &str, items: &[(String, usize)], name: &dyn Fn(&str) -> String| {
        if items.len() < 2 && current_operator(q, key).is_none() {
            return;
        }
        let cur = current_operator(q, key);
        h.push_str(&format!(r#"<h3>{title}</h3><div class="facet">"#));
        if cur.is_some() {
            h.push_str(&format!(r#"<a href="/search?q={}">Tutti</a><span></span>"#, enc(&without_operator(q, key))));
        }
        for (v, n) in items {
            let on = cur.as_deref() == Some(v.as_str());
            h.push_str(&format!(
                r#"<a{} href="/search?q={}">{}</a><span>{}</span>"#,
                if on { r#" class="on""# } else { "" },
                enc(&with_operator(q, key, v)),
                esc(&name(v)),
                n
            ));
        }
        h.push_str("</div>");
    };
    block("Lingua", "lang", &res.facet_langs, &|l: &str| {
        let n = lang_name(l);
        if n == l { l.to_string() } else { format!("{} ({l})", capitalize(n)) }
    });
    block("Sito", "site", &res.facet_sites, &|s: &str| s.trim_start_matches("www.").to_string());
    h.push_str("</div></aside>");
    h
}

fn capitalize(s: &str) -> String {
    let mut c = s.chars();
    match c.next() {
        Some(f) => f.to_uppercase().collect::<String>() + c.as_str(),
        None => String::new(),
    }
}

async fn search(State(e): State<Arc<Engine>>, Query(p): Query<Params>) -> Response {
    let q = p.q.unwrap_or_default();
    if q.trim().is_empty() {
        return Redirect::to("/").into_response();
    }
    let page_no = p.p.unwrap_or(1).clamp(1, 30);
    let q2 = q.clone();
    let res = match tokio::task::spawn_blocking(move || e.search(&q2, page_no)).await {
        Ok(Ok(r)) => r,
        Ok(Err(err)) => return error_page(&q, &err.to_string()),
        Err(err) => return error_page(&q, &err.to_string()),
    };

    let mut r = String::new();
    if res.total > 0 {
        let label = if res.total == 1 { "risultato" } else { "risultati" };
        let secs = format!("{:.3}", res.took_ms / 1000.0).replace('.', ",");
        let pg = if res.page > 1 { format!(", pagina {}", res.page) } else { String::new() };
        r.push_str(&format!(r#"<p class="meta">Circa {} {label} in {secs} secondi{pg}</p>"#, fmt_int(res.total as u64)));
    }
    if let Some(s) = &res.suggestion {
        r.push_str(&format!(r#"<p class="note spell">Forse cercavi: <a href="/search?q={}">{}</a></p>"#, enc(s), esc(s)));
    }
    if res.partial {
        r.push_str(r#"<p class="note warn">Nessuna pagina contiene tutte le parole cercate. Ecco quelle che ne contengono alcune.</p>"#);
    }
    if res.hits.is_empty() {
        r.push_str(&format!(
            r#"<div class="empty"><p>Nessuna pagina corrisponde a <b>{}</b>.</p><ul><li>Controlla l'ortografia.</li><li>Prova parole diverse o più generiche.</li><li>Usa meno parole, o togli i filtri <code>site:</code> e <code>lang:</code>.</li></ul></div>"#,
            esc(&q)
        ));
    }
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
        r.push_str(&format!(
            r#"<article class="hit"><div class="crumb">{}<span class="path"><span class="host">{}</span>{path}</span>{lang}</div><h3><a href="{}">{}</a></h3><p class="snip">{}</p></article>"#,
            monogram(&h.host),
            esc(h.host.trim_start_matches("www.")),
            esc(&h.url),
            esc(&h.title),
            h.snippet_html
        ));
    }
    if res.pages > 1 {
        r.push_str(r#"<nav class="pager" aria-label="Pagine dei risultati">"#);
        let link = |n: usize, label: &str| format!(r#"<a href="/search?q={}&amp;p={n}">{label}</a>"#, enc(&q));
        if res.page > 1 {
            r.push_str(&link(res.page - 1, "‹ Indietro"));
        }
        let lo = res.page.saturating_sub(4).max(1);
        let hi = (lo + 9).min(res.pages);
        for n in lo..=hi {
            if n == res.page {
                r.push_str(&format!(r#"<span class="cur" aria-current="page">{n}</span>"#));
            } else {
                r.push_str(&link(n, &n.to_string()));
            }
        }
        if res.page < res.pages {
            r.push_str(&link(res.page + 1, "Avanti ›"));
        }
        r.push_str("</nav>");
    }

    let body = format!(
        r#"{}<div class="wrap layout"><main class="res">{r}</main>{}</div>{}"#,
        header(&q),
        facets_panel(&q, &res),
        footer()
    );
    page(&format!("{q} · Scandaglio"), &body, "").into_response()
}

fn error_page(q: &str, msg: &str) -> Response {
    let body = format!(
        r#"{}<div class="wrap doc"><h1>Qualcosa è andato storto</h1><p>{}</p></div>{}"#,
        header(q),
        esc(msg),
        footer()
    );
    page("Errore · Scandaglio", &body, "").into_response()
}

async fn api(State(e): State<Arc<Engine>>, Query(p): Query<Params>) -> Response {
    let q = p.q.unwrap_or_default();
    let page_no = p.p.unwrap_or(1).clamp(1, 30);
    match tokio::task::spawn_blocking(move || e.search(&q, page_no)).await {
        Ok(Ok(r)) => Json(r).into_response(),
        _ => (axum::http::StatusCode::INTERNAL_SERVER_ERROR, "errore").into_response(),
    }
}

async fn stats(State(e): State<Arc<Engine>>) -> Html<String> {
    let s = e.stats();
    let max = s.langs.first().map(|(_, n)| *n).unwrap_or(1).max(1) as f64;
    let mut bars = String::new();
    for (i, (l, n)) in s.langs.iter().enumerate() {
        let name = if l.is_empty() { "non riconosciuta".to_string() } else { format!("{} ({l})", capitalize(lang_name(l))) };
        let pct = (*n as f64 / max * 100.0).max(0.6);
        let link = if l.is_empty() { esc(&name) } else { format!(r#"<a href="/search?q=lang:{}">{}</a>"#, enc(l), esc(&name)) };
        bars.push_str(&format!(
            r#"<div>{link}</div><div class="bar{}" style="width:{pct:.1}%"></div><div class="n">{}</div>"#,
            if i == 0 { " lead" } else { "" },
            fmt_int(*n as u64)
        ));
    }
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
<div class="figs"><div><b>{}</b><span>pagine indicizzate</span></div><div><b>{}</b><span>siti</span></div><div><b>{}</b><span>parole nel vocabolario</span></div></div>
<h2>Pagine per lingua: {}</h2><div class="bars">{bars}</div></div>{}"#,
        header(""),
        fmt_int(s.docs),
        s.langs.iter().filter(|(l, _)| !l.is_empty()).count(),
        fmt_int(s.docs),
        fmt_int(s.hosts as u64),
        fmt_int(s.vocabulary as u64),
        esc(&lead),
        footer()
    );
    page("Statistiche · Scandaglio", &body, "")
}

async fn help() -> Html<String> {
    let rows = [
        ("gatto nero", "Pagine che contengono tutte le parole, in qualunque punto."),
        ("\"gatto nero\"", "La frase esatta."),
        ("gatto -cane", "Esclude le pagine che contengono «cane»."),
        ("gatto site:wikipedia.org", "Solo pagine di un sito, sottodomini compresi."),
        ("gatto lang:it", "Solo pagine in una lingua, con il codice a due lettere (it, en, de, ja…)."),
    ];
    let mut dl = String::new();
    for (q, d) in rows {
        dl.push_str(&format!(r#"<dt><a href="/search?q={}">{}</a></dt><dd>{}</dd>"#, enc(q), esc(q), esc(d)));
    }
    let body = format!(
        r#"{}<div class="wrap doc"><h1>Come cercare</h1><dl class="ops">{dl}</dl>
<h2>Come sono ordinati i risultati</h2>
<p>Ogni pagina riceve un punteggio di pertinenza (BM25) separato per titolo, intestazioni, indirizzo, descrizione, testo e parole dei link che la citano: il titolo e i link pesano di più. Il punteggio è poi corretto dall'importanza della pagina nel grafo dei link (PageRank) e dalla profondità dell'indirizzo. Ogni sito compare al massimo due volte in cima, così i risultati restano vari.</p>
<h2>Lingue</h2>
<p>Maiuscole e accenti non contano. Per 18 lingue la ricerca trova anche le forme flesse: «gatti» trova «gatto». Cinese e giapponese sono cercati per sequenze di ideogrammi. Se nessuna pagina contiene tutte le parole, compaiono quelle che ne contengono alcune; se una parola sembra scritta male, compare «Forse cercavi».</p>
</div>{}"#,
        header(""),
        footer()
    );
    page("Come cercare · Scandaglio", &body, "")
}

pub async fn serve(engine: Arc<Engine>, addr: &str) -> Result<()> {
    let app = Router::new()
        .route("/", get(home))
        .route("/search", get(search))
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
}
