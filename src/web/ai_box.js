// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
(() => {
  // Panoramica AI: legge gli eventi in streaming (sources, html, done, error)
  // e li mostra; l'HTML arriva già controllato dal server.
  const b = document.getElementById('aibox');
  if (!b) return;
  const T = JSON.parse(b.dataset.t);
  // La colonna laterale viene dopo nella pagina: si cerca al momento dell'uso.
  const sideBox = () => document.getElementById('aisrc');
  const first = b.querySelector('.aio-text');
  const more = b.querySelector('.aio-more');
  const hist = [];
  let first_done = null;

  const drop = () => { b.remove(); const s = sideBox(); if (s) s.remove(); };

  function sse(url, opts, on) {
    return fetch(url, opts).then(r => {
      if (!r.ok || !r.body) throw new Error('ai');
      const rd = r.body.getReader(), dec = new TextDecoder();
      let buf = '';
      const pump = () => rd.read().then(({ done, value }) => {
        if (done) return;
        buf += dec.decode(value, { stream: true });
        let i;
        while ((i = buf.indexOf('\n\n')) >= 0) {
          const blk = buf.slice(0, i);
          buf = buf.slice(i + 2);
          let ev = 'message';
          const d = [];
          for (const l of blk.split('\n')) {
            if (l.startsWith('event:')) ev = l.slice(6).trim();
            else if (l.startsWith('data:')) d.push(l.slice(5).replace(/^ /, ''));
          }
          on(ev, d.join('\n'));
        }
        return pump();
      });
      return pump();
    });
  }

  function fit() {
    if (first.classList.contains('clip') && first.scrollHeight > first.clientHeight + 8) more.hidden = false;
  }

  function turn(txt, inline, q, url, opts, isFirst) {
    let html = '', src = '';
    return sse(url, opts, (ev, d) => {
      if (ev === 'sources') {
        src = d.includes('class="src') ? d : '';
        inline.innerHTML = d;
        const s = sideBox();
        if (isFirst && s && d.includes('class="src')) { s.querySelector('.aio-src').innerHTML = d; s.hidden = false; }
        else if (isFirst && s) s.hidden = true;
      } else if (ev === 'html') {
        html = d;
        txt.innerHTML = d;
        if (isFirst) fit();
      } else if (ev === 'done') {
        const info = JSON.parse(d);
        hist.push({ q, a: info.text, html, src });
        if (isFirst) first_done = info;
        b.classList.add('ready');
      } else if (ev === 'error') {
        if (isFirst) drop(); else txt.textContent = d;
      }
    }).catch(() => { if (isFirst) drop(); });
  }

  // «Mostra di più» apre la risposta, «Mostra di meno» la richiude e torna in cima al riquadro.
  more.onclick = () => {
    const open = first.classList.toggle('clip') === false;
    more.textContent = open ? T.less : T.more;
    more.setAttribute('aria-expanded', open ? 'true' : 'false');
    if (!open) b.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
  };
  // Stesso profilo di ordinamento dei risultati della pagina.
  const pr = b.dataset.pr || '-';
  turn(first, b.querySelector('.aio-src-inline'), b.dataset.q, '/ai?q=' + encodeURIComponent(b.dataset.q) + '&pr=' + encodeURIComponent(pr), {}, true);

  b.querySelector('.aio-ask').onsubmit = e => {
    e.preventDefault();
    const inp = e.target.q;
    const q = inp.value.trim();
    if (!q) return;
    inp.value = '';
    first.classList.remove('clip');
    more.hidden = true;
    const t = document.createElement('div');
    t.className = 'aio-fu';
    t.innerHTML = '<p class="aio-q"></p><div class="aio-text"><div class="aio-load"><i></i><i></i><i></i></div></div><div class="aio-src-inline"></div>';
    t.querySelector('.aio-q').textContent = q;
    b.querySelector('.aio-thread').appendChild(t);
    t.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
    const body = JSON.stringify({ q, pr, history: hist.slice(-6) });
    turn(t.querySelector('.aio-text'), t.querySelector('.aio-src-inline'), q, '/ai', { method: 'POST', headers: { 'content-type': 'application/json' }, body }, false);
  };

  // Passando alla modalità AI la conversazione continua da qui: le risposte già
  // scritte vanno con lei (si vedono e restano nel contesto) e non si rigenerano.
  document.addEventListener('click', e => {
    const a = e.target.closest('a[href^="/modalita-ai"]');
    if (!a || !hist.length) return;
    try { sessionStorage.setItem('scandaglio-ai-mode', JSON.stringify(hist.slice(-12))); } catch (_) {}
  });

  b.querySelector('.aio-acts').onclick = e => {
    const a = e.target.closest('button');
    if (!a) return;
    if (a.dataset.a === 'copy') {
      const text = hist.map(h => h.a).join('\n\n');
      if (navigator.clipboard) navigator.clipboard.writeText(text).then(() => { a.classList.add('on'); a.title = T.copied; });
      return;
    }
    b.querySelectorAll('[data-a=up],[data-a=down]').forEach(x => x.classList.remove('on'));
    a.classList.add('on');
    b.querySelector('.aio-thanks').hidden = false;
    fetch('/ai/voto', { method: 'POST', headers: { 'content-type': 'application/json' }, body: JSON.stringify({ q: b.dataset.q, up: a.dataset.a === 'up', model: (first_done && first_done.model) || '', sources: (first_done && first_done.sources) || [] }) });
  };
})();
