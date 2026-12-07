// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
// Pannellino «Aspetto» della home: effetto e tema cambiati al volo, salvati nel
// cookie delle impostazioni (/impostazioni/aspetto) senza toccare il resto.
const lookBtn = document.querySelector('.lookbtn'), look = document.getElementById('look');
if (lookBtn && look) {
  const open = on => { look.hidden = !on; lookBtn.setAttribute('aria-expanded', on ? 'true' : 'false'); };
  lookBtn.onclick = () => open(look.hidden);
  look.querySelector('.lk-x').onclick = () => { open(false); lookBtn.focus(); };
  document.addEventListener('keydown', e => { if (e.key === 'Escape' && !look.hidden) { open(false); lookBtn.focus(); } });
  document.addEventListener('click', e => { if (!look.hidden && !look.contains(e.target) && !lookBtn.contains(e.target)) open(false); });
  const save = q => fetch('/impostazioni/aspetto?' + q, { credentials: 'same-origin' });
  // Effetto: si salva e la pagina si ricarica col nuovo sfondo (il pannello resta aperto).
  look.querySelectorAll('input[name=lfx]').forEach(i => i.onchange = () => save('fx=' + encodeURIComponent(i.value)).then(() => {
    sessionStorage.setItem('scandaglio-look', '1');
    location.reload();
  }));
  // Tema: subito, senza ricaricare; l'effetto ridisegna i suoi colori.
  look.querySelectorAll('input[name=lth]').forEach(i => i.onchange = () => {
    const v = i.value, root = document.documentElement;
    root.style.colorScheme = v || '';
    if (v) root.dataset.theme = v; else delete root.dataset.theme;
    const meta = document.querySelector('meta[name=color-scheme]');
    if (meta) meta.content = v || 'light dark';
    document.dispatchEvent(new Event('scandaglio-theme'));
    save('th=' + encodeURIComponent(v));
  });
  // Lingua: si salva e la pagina si ricarica nella lingua scelta (il pannello resta aperto).
  const lui = look.querySelector('#lui');
  if (lui) lui.onchange = () => save('ui=' + encodeURIComponent(lui.value)).then(() => {
    sessionStorage.setItem('scandaglio-look', '1');
    location.reload();
  });
  if (sessionStorage.getItem('scandaglio-look')) { sessionStorage.removeItem('scandaglio-look'); open(true); }
}
