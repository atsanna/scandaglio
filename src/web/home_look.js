// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
// Small «Appearance» panel on the home page: effect and theme changed on the fly,
// saved in the settings cookie (/settings/look) without touching the rest.
const lookBtn = document.querySelector('.lookbtn'), look = document.getElementById('look');
if (lookBtn && look) {
  const open = on => { look.hidden = !on; lookBtn.setAttribute('aria-expanded', on ? 'true' : 'false'); };
  lookBtn.onclick = () => open(look.hidden);
  look.querySelector('.lk-x').onclick = () => { open(false); lookBtn.focus(); };
  document.addEventListener('keydown', e => { if (e.key === 'Escape' && !look.hidden) { open(false); lookBtn.focus(); } });
  document.addEventListener('click', e => { if (!look.hidden && !look.contains(e.target) && !lookBtn.contains(e.target)) open(false); });
  const save = q => fetch('/settings/look?' + q, { credentials: 'same-origin' });
  // Effect: saved, then the page reloads with the new background (the panel stays open).
  look.querySelectorAll('input[name=lfx]').forEach(i => i.onchange = () => save('fx=' + encodeURIComponent(i.value)).then(() => {
    sessionStorage.setItem('scandaglio-look', '1');
    location.reload();
  }));
  // Theme: applied at once, without reloading; the effect redraws its colours.
  look.querySelectorAll('input[name=lth]').forEach(i => i.onchange = () => {
    const v = i.value, root = document.documentElement;
    root.style.colorScheme = v || '';
    if (v) root.dataset.theme = v; else delete root.dataset.theme;
    const meta = document.querySelector('meta[name=color-scheme]');
    if (meta) meta.content = v || 'light dark';
    document.dispatchEvent(new Event('scandaglio-theme'));
    save('th=' + encodeURIComponent(v));
  });
  // Language: saved, then the page reloads in the chosen language (the panel stays open).
  const lui = look.querySelector('#lui');
  if (lui) lui.onchange = () => save('ui=' + encodeURIComponent(lui.value)).then(() => {
    sessionStorage.setItem('scandaglio-look', '1');
    location.reload();
  });
  if (sessionStorage.getItem('scandaglio-look')) { sessionStorage.removeItem('scandaglio-look'); open(true); }
}
