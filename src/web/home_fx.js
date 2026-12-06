// Effetti della home (impostazioni «Effetto della home»; ui.home_effect): onda,
// particelle e ricerche disegnati su un canvas al posto della carta nautica,
// oppure un fondo fermo. Si fermano con «riduci animazioni» e a scheda nascosta.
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
    const ctx = cv.getContext('2d');
    // Frammenti per «Ricerche»: esempi di operatori nella lingua della pagina e
    // righe generiche del crawler; mai ricerche vere di qualcuno.
    const words = JSON.parse(fxSea.dataset.words || '[]');
    const TEXT = (words.length ? words : ['site:', 'lang:', 'intitle:', 'filetype:pdf']).join('   ·   ') + '   ·   ';
    const reduce = matchMedia('(prefers-reduced-motion: reduce)');
    const darkQ = matchMedia('(prefers-color-scheme: dark)');
    let W = 0, H = 0, t = 0, last = 0, raf = 0;
    const size = () => {
      const dpr = Math.min(2, devicePixelRatio || 1);
      W = fxSea.clientWidth; H = fxSea.clientHeight;
      cv.width = W * dpr; cv.height = H * dpr;
      ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    };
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
    const colors = () => darkQ.matches
      ? { a: [95, 224, 230], b: [96, 130, 255], fade: [7, 17, 31], glow: [40, 70, 190] }
      : { a: [10, 130, 150], b: [40, 80, 210], fade: [238, 244, 251], glow: [150, 190, 245] };
    const mix = (c, k, al) => `rgba(${c.a.map((v, i) => Math.round(v + (c.b[i] - v) * k)).join(',')},${al})`;
    const frame = now => {
      t += last ? Math.min(0.05, (now - last) / 1000) : 0;
      last = now;
      ctx.clearRect(0, 0, W, H);
      const c = colors();
      const gl = ctx.createRadialGradient(W * 0.78, H * 0.55, 10, W * 0.78, H * 0.55, W * 0.55);
      gl.addColorStop(0, `rgba(${c.glow.join(',')},0.35)`);
      gl.addColorStop(1, `rgba(${c.glow.join(',')},0)`);
      ctx.fillStyle = gl; ctx.fillRect(0, 0, W, H);
      const small = W < 700;
      if (fxMode === 'wave') {
        const rows = small ? 34 : 56;
        ctx.lineWidth = 1;
        for (let r = 0; r < rows; r++) {
          const u = r / (rows - 1), g = ctx.createLinearGradient(0, 0, W, 0);
          g.addColorStop(0, mix(c, 0, 0.16 + 0.70 * u));
          g.addColorStop(1, mix(c, 1, 0.16 + 0.70 * u));
          ctx.strokeStyle = g;
          ctx.beginPath();
          for (let x = -10; x <= W + 10; x += 8) x < 0 ? ctx.moveTo(x, y(u, x)) : ctx.lineTo(x, y(u, x));
          ctx.stroke();
        }
      } else if (fxMode === 'particles') {
        const rows = small ? 30 : 46, step = small ? 7 : 6;
        for (let r = 0; r < rows; r++) {
          const u = r / (rows - 1), s = 0.6 + 1.3 * u;
          for (let x = 0; x <= W; x += step) {
            ctx.fillStyle = mix(c, x / W, (0.2 + 0.75 * u) * (0.45 + 0.55 * crestAt(u, x)));
            ctx.fillRect(x, y(u, x + r * 3), s, s);
          }
        }
      } else if (fxMode === 'queries') {
        const rows = small ? 14 : 22, step = 8.4;
        ctx.font = `${small ? 10 : 11}px ui-monospace,SFMono-Regular,Menlo,monospace`;
        ctx.textBaseline = 'middle';
        for (let r = 0; r < rows; r++) {
          const u = r / (rows - 1), shift = Math.floor(t * 6 * (0.6 + u)) + r * 37;
          for (let x = 0, i = 0; x <= W; x += step, i++) {
            const yy = y(u, x), crest = crestAt(u, x), ch = TEXT[(i + shift) % TEXT.length];
            if (crest > 0.42 && ch !== ' ') {
              ctx.fillStyle = mix(c, x / W, (0.25 + 0.75 * u) * Math.pow(crest, 1.3));
              ctx.fillText(ch, x, yy);
            } else {
              ctx.fillStyle = mix(c, x / W, 0.10 + 0.25 * u);
              ctx.fillRect(x + 2, yy, 1.2, 1.2);
            }
          }
        }
      }
      // Chiarore dietro il riquadro di ricerca, per leggere bene.
      const v = ctx.createRadialGradient(W / 2, H * 0.34, 30, W / 2, H * 0.34, Math.max(260, W * 0.30));
      v.addColorStop(0, `rgba(${c.fade.join(',')},0.88)`);
      v.addColorStop(0.6, `rgba(${c.fade.join(',')},0.45)`);
      v.addColorStop(1, `rgba(${c.fade.join(',')},0)`);
      ctx.fillStyle = v; ctx.fillRect(0, 0, W, H);
      raf = reduce.matches || document.hidden ? 0 : requestAnimationFrame(frame);
    };
    const restart = () => { cancelAnimationFrame(raf); last = 0; raf = requestAnimationFrame(frame); };
    size(); restart();
    addEventListener('resize', () => { size(); if (!raf) restart(); });
    document.addEventListener('visibilitychange', () => { if (!document.hidden && !raf) restart(); });
    darkQ.addEventListener('change', () => { if (!raf) restart(); });
    reduce.addEventListener('change', restart);
  }
}
