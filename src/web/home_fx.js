// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
// Effetti della home (impostazioni «Effetto della home»; ui.home_effect): onda,
// particelle e ricerche disegnati su un canvas al posto della carta nautica,
// oppure un fondo fermo. Si fermano con «riduci animazioni», a scheda nascosta e
// quando la home esce dallo schermo. Per restare fluidi: canvas a risoluzione
// normale, fondo e velo disegnati una volta per dimensione e tema, punti
// raggruppati per colore, caratteri presi da un'immagine preparata.
const fxSea = document.getElementById('sea');
const fxMode = fxSea && fxSea.dataset.fx;
if (fxSea && fxMode && fxMode !== 'chart') {
  fxSea.classList.add('fx-on');
  if (fxMode === 'none') fxSea.classList.add('fx-none');
  else {
    const cv = document.createElement('canvas');
    cv.className = 'fx';
    cv.setAttribute('aria-hidden', 'true');
    fxSea.insertBefore(cv, fxSea.querySelector('.hero'));
    const ctx = cv.getContext('2d', { alpha: false });
    const words = JSON.parse(fxSea.dataset.words || '[]');
    const TEXT = (words.length ? words : ['site:', 'lang:', 'intitle:', 'filetype:pdf']).join('   ·   ') + '   ·   ';
    const reduce = matchMedia('(prefers-reduced-motion: reduce)');
    const darkQ = matchMedia('(prefers-color-scheme: dark)');
    const BANDS = 6, LEVELS = 10;
    let W = 0, H = 0, t = 0, last = 0, raf = 0, visible = true;
    let bg = null, veil = null, palette = [], rowStyles = [], atlas = null, glyph = {}, gw = 0, gh = 0;
    const debug = location.hash === '#fxdebug';
    let spent = 0, frames = 0;

    // Tema scelto (data-theme sulla pagina) o, senza scelta, quello del sistema.
    const isDark = () => { const f = document.documentElement.dataset.theme; return f ? f === 'dark' : darkQ.matches; };
    const colors = () => isDark()
      ? { a: [95, 224, 230], b: [96, 130, 255], bg: [7, 17, 31], glow: [40, 70, 190] }
      : { a: [10, 130, 150], b: [40, 80, 210], bg: [238, 244, 251], glow: [150, 190, 245] };
    const rgb = (c, k) => c.a.map((v, i) => Math.round(v + (c.b[i] - v) * k));
    const layer = () => { const c = document.createElement('canvas'); c.width = W; c.height = H; return c; };

    // Tutto ciò che non si muove: fondo con chiarore, velo dietro la ricerca,
    // colori a gruppi, sfumature delle righe, caratteri pronti.
    function prepare() {
      W = Math.max(1, fxSea.clientWidth); H = Math.max(1, fxSea.clientHeight);
      const dpr = fxMode === 'wave' ? Math.min(1.5, devicePixelRatio || 1) : 1;
      cv.width = Math.round(W * dpr); cv.height = Math.round(H * dpr);
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
      const c = colors();
      bg = layer();
      let g = bg.getContext('2d');
      g.fillStyle = `rgb(${c.bg.join(',')})`; g.fillRect(0, 0, W, H);
      let gr = g.createRadialGradient(W * 0.78, H * 0.55, 10, W * 0.78, H * 0.55, W * 0.55);
      gr.addColorStop(0, `rgba(${c.glow.join(',')},0.35)`); gr.addColorStop(1, `rgba(${c.glow.join(',')},0)`);
      g.fillStyle = gr; g.fillRect(0, 0, W, H);
      veil = layer();
      g = veil.getContext('2d');
      gr = g.createRadialGradient(W / 2, H * 0.34, 30, W / 2, H * 0.34, Math.max(260, W * 0.30));
      gr.addColorStop(0, `rgba(${c.bg.join(',')},0.88)`); gr.addColorStop(0.6, `rgba(${c.bg.join(',')},0.45)`); gr.addColorStop(1, `rgba(${c.bg.join(',')},0)`);
      g.fillStyle = gr; g.fillRect(0, 0, W, H);
      palette = [];
      for (let b = 0; b < BANDS; b++) {
        const col = rgb(c, b / (BANDS - 1));
        palette.push(Array.from({ length: LEVELS }, (_, k) => `rgba(${col.join(',')},${((k + 1) / LEVELS).toFixed(2)})`));
      }
      rowStyles = [];
      if (fxMode === 'wave') {
        const rows = W < 700 ? 30 : 46;
        for (let r = 0; r < rows; r++) {
          const u = r / (rows - 1), al = 0.16 + 0.70 * u, lg = ctx.createLinearGradient(0, 0, W, 0);
          lg.addColorStop(0, `rgba(${rgb(c, 0).join(',')},${al})`); lg.addColorStop(1, `rgba(${rgb(c, 1).join(',')},${al})`);
          rowStyles.push(lg);
        }
      }
      if (fxMode === 'queries') {
        // Un'immagine con ogni carattere usato, in ciascun colore della sfumatura.
        const chars = [...new Set(TEXT.replace(/\s/g, ''))];
        const fs = W < 700 ? 10 : 11;
        gw = Math.ceil(fs * 0.7) + 2; gh = fs + 4;
        atlas = document.createElement('canvas');
        atlas.width = gw * chars.length; atlas.height = gh * BANDS;
        const a = atlas.getContext('2d');
        a.font = `${fs}px ui-monospace,SFMono-Regular,Menlo,monospace`;
        a.textBaseline = 'middle';
        glyph = {};
        chars.forEach((ch, i) => { glyph[ch] = i; });
        for (let b = 0; b < BANDS; b++) {
          a.fillStyle = `rgb(${rgb(c, b / (BANDS - 1)).join(',')})`;
          chars.forEach((ch, i) => a.fillText(ch, i * gw + 1, b * gh + gh / 2));
        }
      }
    }

    // La superficie: riga u (0 = lontana, 1 = vicina), ascissa x, tempo t; un
    // nastro che attraversa la pagina in diagonale, più ampio verso chi guarda.
    const y = (u, x) => {
      const base = H * (0.16 + 0.70 * u) + (x / W - 0.5) * H * 0.30 * (1 - u);
      const amp = H * (0.05 + 0.11 * u);
      return base + amp * (0.55 * Math.sin(x * 0.0042 + t * 0.55 + u * 3.1)
        + 0.30 * Math.sin(x * 0.0091 - t * 0.38 + u * 5.3)
        + 0.15 * Math.sin(x * 0.0173 + t * 0.9 + u * 1.7));
    };
    const crestAt = (u, x) => 0.5 + 0.5 * Math.sin(x * 0.0042 + t * 0.55 + u * 3.1);
    const band = x => Math.min(BANDS - 1, Math.max(0, Math.floor((x / W) * BANDS)));
    const level = a => Math.min(LEVELS - 1, Math.max(0, Math.round(a * LEVELS) - 1));

    function draw() {
      ctx.drawImage(bg, 0, 0, W, H);
      const small = W < 700;
      if (fxMode === 'wave') {
        ctx.lineWidth = 1;
        const rows = rowStyles.length, step = small ? 12 : 10;
        for (let r = 0; r < rows; r++) {
          const u = r / (rows - 1);
          ctx.strokeStyle = rowStyles[r];
          ctx.beginPath();
          ctx.moveTo(-step, y(u, -step));
          for (let x = 0; x <= W + step; x += step) ctx.lineTo(x, y(u, x));
          ctx.stroke();
        }
      } else if (fxMode === 'particles') {
        // Punti raggruppati per colore e trasparenza: poche decine di riempimenti per fotogramma.
        const rows = small ? 26 : 38, step = small ? 8 : 7;
        const buckets = new Map();
        for (let r = 0; r < rows; r++) {
          const u = r / (rows - 1), s = 0.7 + 1.3 * u;
          for (let x = 0; x <= W; x += step) {
            const key = band(x) * LEVELS + level((0.2 + 0.75 * u) * (0.45 + 0.55 * crestAt(u, x)));
            let arr = buckets.get(key);
            if (!arr) buckets.set(key, (arr = []));
            arr.push(x, y(u, x + r * 3), s);
          }
        }
        for (const [key, arr] of buckets) {
          ctx.fillStyle = palette[(key / LEVELS) | 0][key % LEVELS];
          ctx.beginPath();
          for (let i = 0; i < arr.length; i += 3) ctx.rect(arr[i], arr[i + 1], arr[i + 2], arr[i + 2]);
          ctx.fill();
        }
      } else if (fxMode === 'queries') {
        const rows = small ? 12 : 18, step = 9;
        const dots = new Map();
        for (let r = 0; r < rows; r++) {
          const u = r / (rows - 1), shift = Math.floor(t * 6 * (0.6 + u)) + r * 37;
          for (let x = 0, i = 0; x <= W; x += step, i++) {
            const yy = y(u, x), crest = crestAt(u, x), ch = TEXT[(i + shift) % TEXT.length];
            const gi = glyph[ch];
            if (crest > 0.42 && gi !== undefined) {
              ctx.globalAlpha = Math.min(1, (0.25 + 0.75 * u) * Math.pow(crest, 1.3));
              ctx.drawImage(atlas, gi * gw, band(x) * gh, gw, gh, x, yy - gh / 2, gw, gh);
            } else {
              const key = band(x) * LEVELS + level(0.10 + 0.25 * u);
              let arr = dots.get(key);
              if (!arr) dots.set(key, (arr = []));
              arr.push(x + 2, yy);
            }
          }
        }
        ctx.globalAlpha = 1;
        for (const [key, arr] of dots) {
          ctx.fillStyle = palette[(key / LEVELS) | 0][key % LEVELS];
          ctx.beginPath();
          for (let i = 0; i < arr.length; i += 2) ctx.rect(arr[i], arr[i + 1], 1.2, 1.2);
          ctx.fill();
        }
      }
      ctx.drawImage(veil, 0, 0, W, H);
    }

    const running = () => visible && !document.hidden && !reduce.matches;
    function frame(now) {
      t += last ? Math.min(0.05, (now - last) / 1000) : 0;
      last = now;
      const t0 = debug ? performance.now() : 0;
      draw();
      if (debug) {
        spent += performance.now() - t0; frames++;
        if (frames === 120) { console.log(`effetto ${fxMode}: ${(spent / frames).toFixed(2)} ms per fotogramma`); spent = 0; frames = 0; }
      }
      raf = running() ? requestAnimationFrame(frame) : 0;
    }
    const start = () => { if (!raf) { last = 0; raf = requestAnimationFrame(frame); } };
    prepare(); start();
    let resizeTimer = 0;
    addEventListener('resize', () => { clearTimeout(resizeTimer); resizeTimer = setTimeout(() => { prepare(); if (!raf) draw(); }, 120); });
    document.addEventListener('visibilitychange', () => { if (running()) start(); });
    const retheme = () => { prepare(); if (running()) start(); else draw(); };
    darkQ.addEventListener('change', retheme);
    document.addEventListener('scandaglio-theme', retheme);
    reduce.addEventListener('change', () => { if (running()) start(); });
    if ('IntersectionObserver' in window) {
      new IntersectionObserver(es => { visible = es[0].isIntersecting; if (running()) start(); }).observe(fxSea);
    }
  }
}
