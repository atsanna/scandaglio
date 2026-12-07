// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
// AI mode: conversation with answers streamed from /ai (events
// sources, html, done, error). The conversation stays in the browser tab
// (sessionStorage) until a new one is started.
const main = document.getElementById("aim"), T = JSON.parse(main.dataset.t);
const thread = main.querySelector(".aim-thread"), form = document.querySelector(".aim-ask");
const KEY = "scandaglio-ai-mode";
let hist = JSON.parse(sessionStorage.getItem(KEY) || "[]"), busy = false;

function sse(url, opts, on) {
  return fetch(url, opts).then(r => {
    if (!r.ok || !r.body) throw new Error("ai");
    const rd = r.body.getReader(), dec = new TextDecoder();
    let buf = "";
    const pump = () => rd.read().then(({ done, value }) => {
      if (done) return;
      buf += dec.decode(value, { stream: true });
      let i;
      while ((i = buf.indexOf("\n\n")) >= 0) {
        const blk = buf.slice(0, i);
        buf = buf.slice(i + 2);
        let ev = "message";
        const d = [];
        for (const l of blk.split("\n")) {
          if (l.startsWith("event:")) ev = l.slice(6).trim();
          else if (l.startsWith("data:")) d.push(l.slice(5).replace(/^ /, ""));
        }
        on(ev, d.join("\n"));
      }
      return pump();
    });
    return pump();
  });
}

function bubble(q) {
  const t = document.createElement("section");
  t.className = "aim-turn";
  t.innerHTML = '<p class="aio-q"></p><div class="aio-text"><div class="aio-load"><i></i><i></i><i></i></div></div><div class="aim-src"></div>';
  t.querySelector(".aio-q").textContent = q;
  thread.appendChild(t);
  main.classList.add("talking");
  return t;
}

// Sources of a turn (the cards the server sends) with their heading.
function srcBlock(d) {
  if (!d || !d.includes('class="src')) return "";
  return d.startsWith("<h3>") ? d : `<h3>${T.sources}</h3>${d}`;
}

// Turns already done (when reloading the page, or coming from the AI overview of
// the results): question, HTML answer, sources.
for (const h of hist) {
  const t = bubble(h.q);
  t.querySelector(".aio-text").innerHTML = h.html || "";
  t.querySelector(".aim-src").innerHTML = srcBlock(h.src);
}

function ask(q) {
  if (busy || !q) return;
  busy = true;
  const t = bubble(q);
  t.scrollIntoView({ behavior: "smooth", block: "start" });
  const txt = t.querySelector(".aio-text"), src = t.querySelector(".aim-src");
  // Ranking profile from the address (pr=), if present: otherwise the one from the settings.
  const body = JSON.stringify({ q, pr: main.dataset.pr || null, history: hist.slice(-6).map(h => ({ q: h.q, a: h.a })) });
  let html = "", sources = "";
  sse("/ai", { method: "POST", headers: { "content-type": "application/json" }, body }, (ev, d) => {
    if (ev === "sources") { sources = d.includes('class="src') ? d : ""; src.innerHTML = srcBlock(sources); }
    else if (ev === "html") { html = d; txt.innerHTML = d; }
    else if (ev === "done") {
      hist.push({ q, a: JSON.parse(d).text, html, src: sources });
      sessionStorage.setItem(KEY, JSON.stringify(hist.slice(-12)));
    } else if (ev === "error") txt.textContent = d;
  }).catch(() => { txt.textContent = T.error; }).finally(() => { busy = false; });
}

form.onsubmit = e => {
  e.preventDefault();
  const q = form.q.value.trim();
  form.q.value = "";
  ask(q);
};
document.querySelector(".aim-new").onclick = () => {
  hist = [];
  sessionStorage.removeItem(KEY);
  thread.innerHTML = "";
  main.classList.remove("talking");
  form.q.focus();
};
// Coming from the search box (?q=…), start with that question.
// A question that is not part of the current conversation starts a new
// one: answers about another topic must not end up in the context.
const first = main.dataset.q.trim();
if (first && !hist.some(h => h.q === first)) {
  hist = [];
  sessionStorage.removeItem(KEY);
  thread.innerHTML = "";
  main.classList.remove("talking");
  ask(first);
}
else if (!hist.length) form.q.focus();
