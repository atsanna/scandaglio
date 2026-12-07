// SPDX-License-Identifier: AGPL-3.0-or-later
// Copyright (C) 2026 Antonio Sanna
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
  const sr=sea.getBoundingClientRect(),fr=box.getBoundingClientRect(),br=btns.getBoundingClientRect();
  // The box of the central content (logo, search, buttons, figures), not of the whole column.
  const kids=[...hero.children].map(c=>c.getBoundingClientRect()).filter(r=>r.height>0);
  const hr={left:Math.min(...kids.map(r=>r.left)),right:Math.max(...kids.map(r=>r.right)),top:Math.min(...kids.map(r=>r.top)),bottom:Math.max(...kids.map(r=>r.bottom))};
  const boxr={x0:Math.min(hr.left,fr.left)-sr.left-30,x1:Math.max(hr.right,fr.right)-sr.left+30,y0:hr.top-sr.top-10,y1:Math.max(br.bottom,hr.bottom)-sr.top+16};
  // The sounding line starts below the central block (search, buttons and figures), it does not cross it.
  const fx=fr.left-sr.left+Math.min(64,fr.width*.12),fy=Math.max(br.bottom,hr.bottom)-sr.top+10;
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
