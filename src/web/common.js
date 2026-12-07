// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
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
