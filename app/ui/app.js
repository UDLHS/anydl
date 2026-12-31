'use strict';
/* anydl desktop UI. Talks to the Rust backend through Tauri; without Tauri
   (opened in a normal browser) it runs on a small fake backend so the UI can
   be checked on its own. */
const $ = s => document.querySelector(s);
const $$ = s => [...document.querySelectorAll(s)];
const T = window.__TAURI__;
const call = T ? (cmd, args) => T.core.invoke(cmd, args) : (cmd, args) => mock(cmd, args || {});
const on = T ? (ev, f) => T.event.listen(ev, e => f(e.payload)) : () => {};
const esc = s => String(s ?? '').replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));

const ICON = {
  Video:'<svg viewBox="0 0 16 16"><rect x="1" y="3" width="14" height="10" rx="2" fill="#d64545"/><path d="M6.5 5.5l4 2.5-4 2.5z" fill="#fff"/></svg>',
  Music:'<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="7" fill="#7a5bd6"/><path d="M7 4.5v5.2a1.6 1.6 0 1 0 1 1.5V6.5l2.5-.7V4z" fill="#fff"/></svg>',
  Programs:'<svg viewBox="0 0 16 16"><rect x="1" y="2" width="14" height="12" rx="2" fill="#1f7ae0"/><rect x="1" y="2" width="14" height="3" rx="1" fill="#0e5bb5"/><path d="M5 8l2 2-2 2M8.5 12h3" stroke="#fff" fill="none" stroke-width="1.3"/></svg>',
  Compressed:'<svg viewBox="0 0 16 16"><rect x="2" y="1" width="12" height="14" rx="2" fill="#d98a00"/><path d="M8 1v2h-1v2h1v2h-1v2h1v2" stroke="#fff" stroke-width="1.2" fill="none"/></svg>',
  Documents:'<svg viewBox="0 0 16 16"><path d="M3 1h7l3 3v11H3z" fill="#2e9e4f"/><path d="M5 7h6M5 9.5h6M5 12h4" stroke="#fff" stroke-width="1.2"/></svg>',
  Images:'<svg viewBox="0 0 16 16"><rect x="1" y="2" width="14" height="12" rx="2" fill="#0f9ab8"/><circle cx="5" cy="6" r="1.5" fill="#fff"/><path d="M2 13l4-4 3 3 2-2 4 3" fill="#fff9"/></svg>',
  General:'<svg viewBox="0 0 16 16"><path d="M3 1h7l3 3v11H3z" fill="#8a94a3"/></svg>',
  Folder:'<svg viewBox="0 0 16 16"><path d="M1 3h5l1.5 1.5H15V13H1z" fill="#e8b84a"/></svg>',
  Unfinished:'<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="7" fill="#d98a00"/><path d="M8 4v4l3 2" stroke="#fff" stroke-width="1.5" fill="none"/></svg>',
  Finished:'<svg viewBox="0 0 16 16"><circle cx="8" cy="8" r="7" fill="#2e9e4f"/><path d="M4.5 8l2.5 2.5 4.5-5" stroke="#fff" stroke-width="1.6" fill="none"/></svg>',
  Queue:'<svg viewBox="0 0 16 16"><path d="M2 3h9M2 7h9M2 11h6" stroke="#6b7482" stroke-width="2"/><path d="M11 9l4 2.5-4 2.5z" fill="#1f7ae0"/></svg>',
  Torrent:'<svg viewBox="0 0 16 16"><path d="M3 2h3v6a2 2 0 0 0 4 0V2h3v6a5 5 0 0 1-10 0z" fill="#3d8b37"/><path d="M3 2h3v2.5H3zM10 2h3v2.5h-3z" fill="#c9d2dc"/></svg>',
};
const CATS = ['Compressed','Documents','Music','Programs','Video','Images'];
const KB = 1024, MB = KB*KB, GB = MB*KB;
const fmt = b => !b ? '' : b>=GB ? (b/GB).toFixed(2)+' GB' : b>=MB ? (b/MB).toFixed(b>=100*MB?0:1)+' MB' : b>=KB ? (b/KB).toFixed(0)+' KB' : b+' B';
const eta = s => !isFinite(s)||s<=0 ? '' : s<60 ? Math.ceil(s)+' sec' : s<3600 ? Math.floor(s/60)+' min '+Math.round(s%60)+' sec' : Math.floor(s/3600)+' h '+Math.round(s/60%60)+' min';
const when = t => { if(!t) return ''; const d=new Date(t*1000), n=new Date();
  const hm=d.toTimeString().slice(0,5); if(d.toDateString()===n.toDateString()) return 'Today '+hm;
  const y=new Date(n-864e5); if(d.toDateString()===y.toDateString()) return 'Yesterday '+hm; return d.toLocaleDateString(); };

let jobs = [], settings = {}, filter = 'all', selected = new Set(), sortKey = 'added', sortDir = -1;
const hist = {};      // speed history per job for the graph
let progId = null, detailsOpen = true;

/* ---------- list ---------- */
const COLS = [['name','File Name'],['size','Size'],['status','Status'],['eta','Time left'],['speed','Transfer rate'],['added','Last try','hide-sm'],['site','Source','hide-sm']];
function heads(){
  $('#heads').innerHTML = COLS.map(([k,l,c])=>`<th data-k="${k}" class="${c||''}">${l}${sortKey===k?`<span class="arrow">${sortDir>0?'▲':'▼'}</span>`:''}</th>`).join('');
  $$('#heads th').forEach(th=>th.onclick=()=>{ const k=th.dataset.k; sortDir = sortKey===k ? -sortDir : 1; sortKey=k; heads(); render(); });
}
const isUnfinished = j => j.status!=='done';
function visible(){
  let v = jobs.filter(j => filter==='all' || (filter.startsWith('cat:') && j.category===filter.slice(4)) ||
    (filter==='unfinished' && isUnfinished(j)) || (filter==='torrents' && j.kind==='torrent') || (filter==='finished' && j.status==='done') || (filter==='queue' && ['queued','later'].includes(j.status)));
  const key = j => sortKey==='eta' ? (j.speed? (j.size-j.done)/j.speed : 1e12) : sortKey==='status' ? j.status : (j[sortKey] ?? '');
  return [...v].sort((a,b)=>{ const x=key(a), y=key(b); return (x>y?1:x<y?-1:0)*sortDir; });
}
function statusCell(j){
  const p = j.size ? Math.min(100, j.done/j.size*100) : 0;
  switch(j.status){
    case 'done': return '<span class="done">Complete</span>';
    case 'error': return `<span class="err" title="${esc(j.error)}">Error: ${esc(j.error)}</span>`;
    case 'queued': return '<span class="muted">Queued</span>';
    case 'later': return '<span class="muted">In queue (later)</span>';
  }
  if(!j.size) return `<span class="muted">${j.status==='paused'?'Paused':esc(j.stage||'Starting…')} · ${fmt(j.done)||'0 B'}</span>`;
  return `<div class="st"><span class="${j.status==='paused'?'paused':''}" style="width:34px">${percent(p)}</span><div class="mini"><i style="width:${p}%;${j.status==='paused'?'background:var(--warn)':''}"></i></div></div>`;
}
function sideTree(){
  const c = f => jobs.filter(f).length;
  const node=(key,label,icon,n,l2)=>`<div class="node ${l2?'l2':''} ${filter===key?'on':''}" data-f="${key}">${ICON[icon]}${label}<span class="n">${n||''}</span></div>`;
  $('#side').innerHTML = '<div class="h">Categories</div>'+node('all','All Downloads','Folder',jobs.length)+
    CATS.map(k=>node('cat:'+k,k,k,c(j=>j.category===k),1)).join('')+
    node('torrents','Torrents','Torrent',c(j=>j.kind==='torrent'))+node('unfinished','Unfinished','Unfinished',c(isUnfinished))+node('finished','Finished','Finished',c(j=>j.status==='done'))+
    '<div class="h">Queues</div>'+node('queue','Main download queue','Queue',c(j=>['queued','later'].includes(j.status)));
  $$('.node').forEach(n=>n.onclick=()=>{filter=n.dataset.f; render();});
}
function render(){
  sideTree();
  const v = visible();
  $('#rows').innerHTML = v.map(j=>`<tr data-id="${j.id}" class="${selected.has(j.id)?'sel':''}">
    <td class="name">${j.kind==='torrent'?ICON.Torrent:ICON[j.category]||ICON.General}<span title="${esc(j.name)}">${esc(j.name)}</span></td>
    <td>${fmt(j.size)}</td><td>${statusCell(j)}</td>
    <td>${j.status==='running'&&j.speed&&j.size?eta((j.size-j.done)/j.speed):''}</td>
    <td>${j.status==='running'&&j.speed?fmt(j.speed)+'/s':''}</td>
    <td class="hide-sm">${when(j.finished||j.added)}</td><td class="hide-sm">${esc(j.site)}</td></tr>`).join('');
  $('#empty').style.display = v.length ? 'none' : 'block';
  $$('#rows tr').forEach(tr=>{
    const id=+tr.dataset.id;
    tr.onmousedown=e=>{ if(e.button===2 && selected.has(id)) return;
      if(e.ctrlKey){ selected.has(id)?selected.delete(id):selected.add(id); }
      else if(e.shiftKey && selected.size){ const ids=v.map(j=>j.id), a=ids.indexOf([...selected].pop()), b=ids.indexOf(id); ids.slice(Math.min(a,b),Math.max(a,b)+1).forEach(x=>selected.add(x)); }
      else { selected=new Set([id]); }
      render(); };
    tr.ondblclick=()=>{ const j=byId(id); j.status==='done' ? act('open') : openProg(id); };
    tr.oncontextmenu=e=>{ e.preventDefault(); showCtx(e.clientX,e.clientY); };
  });
  const act_ = jobs.filter(j=>j.status==='running');
  $('#sCount').textContent = jobs.length; $('#sActive').textContent = act_.length;
  $('#sSpeed').textContent = (fmt(act_.reduce((s,j)=>s+j.speed,0))||'0 B')+'/s';
  const sel = sel1();
  $('#bResume').disabled = !selJobs().some(j=>['paused','error','later'].includes(j.status));
  $('#bStop').disabled = !selJobs().some(j=>['running','queued','later'].includes(j.status));
  $('#bDel').disabled = !sel;
  renderProg();
}
const byId = id => jobs.find(j=>j.id===id);
const selJobs = () => jobs.filter(j=>selected.has(j.id));
const sel1 = () => selJobs()[0];

async function refresh(){
  try { jobs = await call('list_downloads'); } catch(e) { return; }
  for(const j of jobs){ if(j.status==='running'){ (hist[j.id] ||= []).push(j.speed); if(hist[j.id].length>80) hist[j.id].shift(); } }
  for(const id of [...selected]) if(!byId(id)) selected.delete(id);
  render();
}

/* ---------- dialogs ---------- */
function center(d){ const r=d.getBoundingClientRect(); d.style.left=Math.max(10,(innerWidth-r.width)/2)+'px'; d.style.top=Math.max(10,(innerHeight-r.height)/2.6)+'px'; }
function keepVisible(d){
  const r=d.getBoundingClientRect();
  d.style.left=Math.max(0,Math.min(r.left,innerWidth-r.width-10))+'px';
  d.style.top=Math.max(0,Math.min(r.top,innerHeight-r.height-10))+'px';
}
function watchDialogSizes(){
  addEventListener('resize',()=>{ closeMenus(); $$('.dlg.show').forEach(keepVisible); });
  if(typeof ResizeObserver==='undefined') return;
  const observer=new ResizeObserver(entries=>{
    for(const {target} of entries) if(target.classList.contains('show')) keepVisible(target);
  });
  $$('.dlg').forEach(d=>observer.observe(d));
}
function show(id, modal=true){ closeMenus(); const d=$(id); if(modal) $('#dim').classList.add('show'); d.classList.add('show'); center(d); return d; }
function hide(id){
  if(id==='#dInfo'){
    if(pending?.saving) return;
    const token=pending?.token;
    pending=null;
    if(toolsView?.body==='#infoBody') toolsView=null;
    if(token!=null) call('dismiss_link',{token}).then(nextPrompt).catch(saveError);
    else queueMicrotask(nextPrompt);
  }
  if(id==='#dMsg') $('#mBody').replaceChildren();
 $(id).classList.remove('show'); if(!$$('.dlg.show').some(d=>d.id!=='dProg')) $('#dim').classList.remove('show'); if(id==='#dProg') progId=null; }
function hideAll(){
  if(pending?.saving) return;
  if(pending) hide('#dInfo');
  $('#mBody').replaceChildren();
  $$('.dlg').forEach(d=>d.classList.remove('show')); $('#dim').classList.remove('show'); progId=null; }
$$('[data-close]').forEach(b=>b.onclick=()=>hide('#'+b.closest('.dlg').id));
$('#dim').onclick=hideAll;
$$('.dlg .dt').forEach(bar=>{
  bar.onmousedown=e=>{ if(e.target.closest('button')) return; const dl=bar.parentElement, r=dl.getBoundingClientRect(), ox=e.clientX-r.left, oy=e.clientY-r.top;
    const mv=ev=>{dl.style.left=(ev.clientX-ox)+'px'; dl.style.top=Math.max(0,ev.clientY-oy)+'px';keepVisible(dl);};
    const up=()=>{removeEventListener('mousemove',mv);removeEventListener('mouseup',up);};
    addEventListener('mousemove',mv); addEventListener('mouseup',up); };
});
function message(title, html){ $('#mTitle').textContent=title; $('#mBody').innerHTML=html; show('#dMsg'); }

/* ---------- status window ---------- */
const percent = p => p>0 && p<1 ? '<1%' : Math.min(99,Math.floor(p))+'%';
function openProg(id){ progId=id; renderProg(); if(progId!==null) show('#dProg', false); }
function renderProg(){
  if(progId===null) return;
  const j = byId(progId); if(!j){ hide('#dProg'); return; }
  const p = j.size ? Math.min(100, j.done/j.size*100) : 0;
  const unsized = j.status!=='done' && !j.size;   // the server didn't say how big it is
  $('#pTitle').textContent = unsized && !j.done ? j.name : `${unsized ? fmt(j.done) : j.status==='done'?'100%':percent(p)} ${j.name}`;
  $('#pUrl').textContent = j.url;
  const paused = j.kind==='file' && !j.resumable && j.response ? 'Paused · If the connection closes, Resume starts over' : 'Paused';
  $('#pStatus').textContent = {running:j.stage||'Receiving data…',done:'Complete',paused,error:'Error: '+(j.error||''),queued:'Waiting for a free slot',later:'In queue (download later)'}[j.status];
  $('#pSize').textContent = fmt(j.size) || (j.status==='done' ? '0 B' : j.response ? 'No total in the response headers' : 'Waiting for size');
  $('#pDone').textContent = j.status==='done' ? fmt(j.size)||'0 B' : `${fmt(j.done)||'0 B'}${j.size?` (${Math.min(99.99,p).toFixed(2)} %)`:''}`;
  const tor = j.kind==='torrent';
  $('#pRate').textContent = j.status==='running' && j.speed ? `${fmt(j.speed)}/s  ·  ${j.conns} ${tor?'peer':'connection'}${j.conns===1?'':'s'}` : '';
  $('#pSegLabel').textContent = tor ? 'Files and how much of each has arrived' : 'Start positions and download progress by connections';
  $('#pEta').textContent = j.status==='running' && j.speed && j.size ? eta((j.size-j.done)/j.speed) : '';
  $('#pResume').textContent = j.kind!=='file' || j.resumable ? 'Yes' : j.resume_reason || (['running','queued'].includes(j.status)?'Checking…':'Unavailable');
  $('#pHeaders').textContent = j.response || '';
  $('#pHeaders').hidden = !j.response;
  $('#pPath').textContent = j.path || j.dir;
  $('#pBar').style.width = (j.status==='done' ? 100 : unsized ? (j.status==='running' ? 100 : 0) : p)+'%';
  $('#pBar').classList.toggle('moving', unsized && j.status==='running');
  $('#pCancel').style.display = j.status==='done' ? 'none' : '';
  $('#pPause').disabled = !['running','queued'].includes(j.status);
  $('#pContinue').disabled = !['paused','later','error'].includes(j.status);
  $('#pPause').style.display = $('#pContinue').style.display = j.status==='done' ? 'none' : '';
  $('#pOpen').style.display = $('#pFolder').style.display = j.status==='done' ? '' : 'none';
  const segs = j.segs || [], total = j.size || 1;
  $('#pSegs').innerHTML = (unsized && !tor ? [] : segs).map(([a,b,pos])=>`<i style="left:${a/total*100}%;width:${(pos-a)/total*100}%"></i><b style="left:${a/total*100}%"></b>`).join('')
    || (j.status==='done' ? '<i style="left:0;width:100%"></i>' : '');
  $('#pConn').innerHTML = segs.map(([a,b,pos],i)=>`<tr><td>${i+1}</td><td>${fmt(pos-a)||'0 B'}${tor?` of ${fmt(b-a)||'0 B'}`:''}</td><td>${b && pos>=b?'Part received':j.status==='running'?(tor?'Downloading…':'Receiving data…'):'Idle'}</td></tr>`).join('');
  const h = hist[j.id] || [], mx = Math.max(1,...h);
  $('#pGraph').innerHTML = h.length>1 ? `<polyline fill="none" stroke="var(--accent)" stroke-width="2" vector-effect="non-scaling-stroke" points="${h.map((v,i)=>`${i*400/79},${44-v/mx*40}`).join(' ')}"/>` : '';
  $('#details').style.display = detailsOpen ? 'block' : 'none';
  $('#pDetails').textContent = detailsOpen ? '<< Hide details' : 'Show details >>';
}
$('#pDetails').onclick=()=>{detailsOpen=!detailsOpen; renderProg();};
$('#pCancel').onclick=async()=>{ const j=byId(progId); if(!j) return;
  if(j.done>10*1048576 && !confirm(`Cancel "${j.name}"? The ${fmt(j.done)} downloaded so far will be deleted.`)) return;
  hide('#dProg'); await call('remove',{ids:[j.id], deleteFiles:false}); refresh(); };
$('#pContinue').onclick=()=>call('resume',{ids:[progId]}).then(refresh);
$('#pPause').onclick=async()=>{ const j=byId(progId); if(!j) return;
  await call('pause',{ids:[j.id]}); refresh(); };
$('#pOpen').onclick=()=>call('open_file',{id:progId});
$('#pFolder').onclick=()=>call('open_folder',{id:progId});

/* ---------- add link → Download File Info ---------- */
let pending = null;   // {info, token}
const infoButtons = [...$('#infoBtns').children];
function askUrl(prefill){ $('#addUrl').value = prefill||''; show('#dAdd'); $('#addUrl').focus(); $('#addUrl').select(); }
$('#addOk').onclick=()=>{ const u=$('#addUrl').value.trim(); if(u){ hide('#dAdd'); openInfo(u); } };
$('#addUrl').onkeydown=e=>{ if(e.key==='Enter') $('#addOk').click(); };
$('#pasteGo').onclick=()=>{ const u=$('#pasteBox').value.trim(); if(u){ $('#pasteBox').value=''; openInfo(u); } else askUrl(); };
$('#pasteBox').onkeydown=e=>{ if(e.key==='Enter') $('#pasteGo').click(); };

function links(text){ return [...new Set((text.match(/(https?:\/\/|magnet:\?)[^\s"'<>]+/gi)||[]).map(u=>u.replace(/[),.;!\]}]+$/,'')))]; }

// Player hints only populate the dialog. The downloader resolves current
// stream URLs under the approved session when Start is pressed.
async function playerHint(url, ext){
  const v = ext?.video;
  if(ext?.kind!=='video' || !v || !/^[\w-]{11}$/.test(v.id) ||
     url!=='https://www.youtube.com/watch?v='+v.id || !Array.isArray(v.qualities)) return null;
  const qualities = v.qualities.filter(q=>Number.isInteger(q.height) && q.height>=72 && q.height<=8640).slice(0,16);
  if(!['mp3','m4a','best'].includes(v.selected) && !qualities.some(q=>'v'+q.height===v.selected)) return null;
  const needs = (await toolList()).filter(t=>['yt-dlp','ffmpeg','deno'].includes(t.id) && !t.installed).map(t=>t.id);
  if(needs.length) return {kind:'tools',needs};
  const title = (ext.title || v.id).slice(0,180);
  const name = title.replace(/[<>:"/\\|?*\x00-\x1f]/g,'_').trim().replace(/[. ]+$/,'') || v.id;
  return {kind:'media',url,site:'YouTube',title,filename:name+'.mp4',category:'Video',
    qualities,selected:v.selected,audio_size:v.audio_size,estimate:true};
}

const nextLinks = [];
function nextPrompt(){
  if(pending) return;
  if(nextLinks.length) openInfo(...nextLinks.shift());
  else checkInbox();
}
async function openInfo(url, ext, withoutTools=false){
  if(pending?.saving) return;
  if(pending && pending.ext!==ext){ nextLinks.push([url,ext]); return; }
  const list = ext ? [url] : links(url);
  for(const u of list.slice(1)) nextLinks.push([u]);
  if(progId!==null) hide('#dProg');
  url = list[0] || url;
  pending = { url, token: ext?.token ?? null, info: null, ext };
  $('#infoBody').innerHTML = `<div class="loading"><div class="spin"></div>Getting link info…</div><div class="row"><label>URL</label><div class="v muted">${esc(url)}</div></div>`;
  $('#infoBtns').replaceChildren(...infoButtons); $('#infoBtns').style.display='none';
  show('#dInfo');
  const myDialog = pending;
  // Chrome had already started this download: its name and size are known.
  const known = ext?.kind==='video' ? (withoutTools ? null : await playerHint(url,ext).catch(()=>null)) : await call('browser_file', { url, filename: ext?.filename || null, size: ext?.size ?? null }).catch(()=>null);
  if(pending!==myDialog) return;
  let info = known ? { ...known, fromBrowser: true } : await call('inspect_link', { url, token: pending.token, fallbacks: ext?.sniffed || [], withoutTools, video: ext?.kind==='video', playing: ext?.kind==='video' && ext.url!==url ? ext.url : null, title: ext?.title || null }).catch(e=>({kind:'error', error:String(e)}));
  if(pending!==myDialog) return;   // dialog was closed or reused
  if(known?.kind==='media'){ const [quality, audio] = wanted(known.selected); call('look_ahead',{url:info.url, token:pending.token, quality, audio}).catch(()=>{}); }
  pending.info = info;
  drawInfo();
  center($('#dInfo'));
}

/* ---------- media tools ---------- */
const LOGIN_HELP = 'If you are signed in to this site in your browser: click the anydl icon in the browser, check that <b>Use my browser logins</b> is ticked, then start the download from the browser. Links pasted here don\'t carry your login.';
let toolsView = null;   // where the tool list is drawn: {body, btns, ids, done, skip}
let toolsBusy = false;
const toolList = async()=> (await call('tools_status')).tools;
function toolRows(list){
  return list.map(t=>`<div class="tool"><div><b>${esc(t.name)}</b> ${t.installed?'':esc(t.version)} <small>${esc(t.purpose)}</small><small>License: ${esc(t.license)} · <button class="lnk" data-tool="${esc(t.id)}" data-lic="1">read it</button> · <button class="lnk" data-tool="${esc(t.id)}">project page</button></small></div><span class="sz">${t.installed?'<span class="done">Installed</span>':fmt(t.size)}</span></div>`).join('');
}
async function drawTools(error){
  const v = toolsView; if(!v) return;
  const list = (await toolList()).filter(t=>v.ids.includes(t.id)), missing = list.filter(t=>!t.installed);
  if(toolsView!==v) return;
  $(v.body).innerHTML = (error ? `<div class="errbox"><b>Couldn't install the tools</b><br>${esc(error)}</div>` : '') +
    `<div>${esc(v.why)}</div><div>${toolRows(v.all ? list : missing)}</div>` +
    (missing.length ? '<div class="muted" style="font-size:12px">These are separate programs by other people. anydl downloads them from their official release pages, checks each one, and keeps them in its own folder. You only do this once.</div>' : '') +
    '<div id="toolsProg"></div>';
  $$(v.body+' [data-tool]').forEach(b=>b.onclick=()=>call('open_tool_page',{id:b.dataset.tool, license:!!b.dataset.lic}));
  const size = missing.reduce((s,t)=>s+t.size,0);
  toolButtons(v, [
    ...(v.skip ? [['Look for files only', v.skip]] : []),
    [missing.length?'Cancel':'Close', v.close],
    ...(missing.length ? [[`${error?'Try again':'Install'} (${fmt(size)})`, ()=>installTools(v, missing.map(t=>t.id)), true]] : []),
  ]);
  center($(v.body).closest('.dlg'));
}
function toolButtons(v, list){
  const b = $(v.btns); b.style.display='flex'; b.replaceChildren(...list.map(([label,f,pri])=>{ const x=document.createElement('button'); x.className='btn'+(pri?' pri':''); x.textContent=label; x.onclick=f; return x; }));
}
async function installTools(v, ids){
  toolsBusy = true;
  toolButtons(v, [['Stop', ()=>call('cancel_tools')]]);
  $('#toolsProg').innerHTML = '<div class="muted" id="toolsNow">Starting…</div><div class="big" style="margin-top:6px"><i id="toolsBar" style="width:0"></i></div>';
  let error = null;
  try { await call('install_tools', { ids }); } catch(e){ error = String(e); }
  toolsBusy = false;
  const open = toolsView===v;
  if(!error){ toast('Media tools installed', 'Ready to use.', 'ok'); if(open) v.done ? v.done() : drawTools(); }
  else if(open) drawTools(error==='stopped' ? null : error);
  else if(error!=='stopped') toast('Media tools not installed', error, 'bad');
}
on('tools-progress', p=>{
  if(!$('#toolsNow')) return;
  const loading = p.stage==='Downloading';
  $('#toolsNow').textContent = `${p.index} of ${p.count}: ${p.stage||'Starting'} ${p.name}` + (loading && p.done ? ` · ${fmt(p.done)} of ${fmt(p.size)}${p.speed?` · ${fmt(p.speed)}/s`:''}` : '…');
  $('#toolsBar').style.width = (loading ? Math.min(100, p.done/p.size*100) : 100)+'%';
});
// Inside Download File Info: the link waits while the tools are installed.
function needTools(ids){
  const again = skip => { const p=pending; if(p){ $('#infoBtns').replaceChildren(...infoButtons); toolsView=null; openInfo(p.url, p.ext, skip); } };
  toolsView = { body:'#infoBody', btns:'#infoBtns', ids, why:'To download video and audio, anydl needs these tools:', close:()=>hide('#dInfo'), done:()=>again(false), skip:()=>again(true) };
  if(toolsBusy){ $('#infoBody').innerHTML = '<div class="loading"><div class="spin"></div>The media tools are being installed. Open this link again when they are ready.</div>'; toolButtons(toolsView, [['Close', ()=>hide('#dInfo')]]); return; }
  drawTools();
}
function offerTools(info){ return info.offer?.length ? '<div class="note"><span class="muted">Looking for an image gallery? gallery-dl may find more here.</span><button class="btn" id="offerGo">Get gallery-dl…</button></div>' : ''; }
function bindOffer(info){ const b=$('#offerGo'); if(b) b.onclick=()=>{ needTools(info.offer); toolsView.why='To download image galleries, anydl needs this tool:'; delete toolsView.skip; }; }
async function openTools(){
  if(toolsBusy) return toolsView?.body==='#toolsBody' ? show('#dTools') : toast('Media tools', 'They are being installed right now.');
  toolsView = { body:'#toolsBody', btns:'#toolsBtns', ids:['yt-dlp','ffmpeg','deno','gallery-dl'], all:true, why:'Video sites and image galleries need these. Files and torrents work without them.', close:()=>hide('#dTools') };
  await drawTools(); show('#dTools');
}
async function toolsSummary(){
  const list = await toolList().catch(()=>[]), miss = list.filter(t=>!t.installed);
  $('#oTools').textContent = miss.length ? `Not installed: ${miss.map(t=>t.name).join(', ')}` : 'All installed';
}
on('tools-changed', toolsSummary);
$('#oToolsOpen').onclick = openTools;

function qualityChips(info){
  const pick = settings.default_quality || 0;
  const qs = info.qualities.slice(0,16);
  // Streams in one quality don't say which. They are still videos.
  const best = !qs.length && (info.estimate || info.category==='Video');
  const choice = info.selected || (qs.length ? 'v'+(qs.find(q=>q.height<=pick && pick) || qs[0]).height : best ? 'best' : 'mp3');
  const chip = (val,label,size,on)=>`<span class="chip ${on?'on':''}" data-q="${val}">${label}${size?`<small>${fmt(size)}</small>`:''}</span>`;
  return (best ? chip('best',info.estimate?'Best available':'Video',null,choice==='best') : '') +
    qs.map(q=>chip('v'+q.height, q.height+'p', q.size, choice==='v'+q.height)).join('') +
    chip('mp3','MP3',null,choice==='mp3') + chip('m4a','M4A',info.audio_size,choice==='m4a');
}
function drawInfo(){
  const info = pending.info, ext = pending.ext;
  if(info.kind==='tools') return needTools(info.needs);
  const btns = $('#infoBtns'); btns.style.display='flex';
  $('#startDl').disabled = $('#later').disabled = false; $('#later').style.display='';
  if(info.kind==='error'){
    $('#infoBody').innerHTML = `<div class="errbox"><b>Can't download this link</b><br>${esc(info.error)}${/log in|login|logged in|\b403\b/i.test(info.error) ? '<br><br>'+LOGIN_HELP : ''}</div>${offerTools(info)}<div class="row"><label>URL</label><div class="v muted">${esc(info.url)}</div></div>`;
    $('#startDl').disabled = true; $('#later').style.display='none'; bindOffer(info); return;
  }
  const cat = info.category || 'General';
  const catSel = `<select class="inp" id="infoCat">${['General',...CATS].map(c=>`<option ${c===cat?'selected':''}>${c}</option>`).join('')}</select>`;
  let top = '', extra = '';
  if(info.kind==='media' || info.kind==='playlist'){
    top = `<div class="row" style="align-items:flex-start;gap:12px">
      ${info.thumbnail?'<div class="thumb"></div>':''}
      <div style="flex:1;min-width:0;display:flex;flex-direction:column;gap:6px">
        <div style="font-weight:600;line-height:1.35">${esc(info.title)}</div>
        <div class="muted">${esc(info.site)}${info.duration?' · '+eta(info.duration).replace(' sec','s'):''}${info.kind==='playlist'?` · ${info.entries.length} items`:''}</div>
        <div class="chips" id="qual">${info.kind==='playlist' ? qualityChips({qualities:[2160,1440,1080,720,480,360].map(h=>({height:h})),audio_size:null}) : qualityChips(info)}</div>
      </div></div>`;
    if(info.kind==='playlist') extra = `<div class="row"><label>Videos</label><label class="check"><input type="checkbox" id="allItems" checked> All</label><span class="muted" id="pickCount"></span></div>
      <div class="picklist" id="items">${info.entries.map((e,i)=>`<label><input type="checkbox" checked data-i="${i}"><span title="${esc(e.title)}">${i+1}. ${esc(e.title)}</span>${e.duration?`<small>${clock(e.duration)}</small>`:''}</label>`).join('')}</div>`;
  } else if(info.kind==='torrent'){
    const tf = info.torrent_files;
    top = `<div class="row" style="gap:10px">${ICON.Torrent.replace('<svg','<svg width="36" height="36"')}<div style="min-width:0"><div style="font-weight:600;overflow:hidden;text-overflow:ellipsis">${esc(info.title)}</div><div class="muted">BitTorrent · ${tf.length} file${tf.length===1?'':'s'} · ${fmt(info.size)}</div></div></div>`;
    if(tf.length>1) extra = `<div class="row"><label>Files</label><label class="check"><input type="checkbox" id="allItems" checked> All</label><span class="muted">untick what you don't want</span></div>
      <div class="picklist" id="items">${tf.slice(0,2000).map((f,i)=>`<label><input type="checkbox" checked data-i="${i}"><span title="${esc(f.path)}">${esc(f.path)}</span><small>${fmt(f.size)||'0 B'}</small></label>`).join('')}</div>`;
  } else if(info.kind==='images' || info.kind==='files'){
    top = `<div style="font-weight:600">${esc(info.title)}</div>`;
    extra = (info.kind==='files' ? `<div class="row"><label>Files</label><label class="check"><input type="checkbox" id="allItems"> All</label><span class="muted">pick the ones you want</span></div>` : '') +
      `<div class="picklist" id="items">${info.files.slice(0,300).map((f,i)=>`<label><input type="checkbox" ${!f.page&&(info.kind==='images'||info.files.length<=4)?'checked':''} data-i="${i}"><span>${esc(f.name)}</span><small>${f.page?'This page':esc(f.category)}</small></label>`).join('')}</div>`;
  } else {
    top = `<div class="row" style="gap:10px">${ICON[cat]?ICON[cat].replace('<svg','<svg width="36" height="36"'):''}<div style="min-width:0"><div style="font-weight:600;overflow:hidden;text-overflow:ellipsis">${esc(info.filename)}</div><div class="muted">${esc(info.site)}${info.page?' · web page, saved as it is':info.fromBrowser?'':' · '+(info.resumable?'resume supported':'safe resume unavailable')}</div></div></div>`;
  }
  const single = info.kind==='file' || info.kind==='media';
  const sized = single || info.kind==='torrent';
  $('#infoBody').innerHTML = top + `
    <div class="row"><label>URL</label><div class="v muted" title="${esc(info.url)}">${esc(info.url)}</div></div>
    <div class="row"><label>Category</label>${catSel}</div>
    <div class="row"><label>${single?'Save As':'Save to'}</label><input class="inp" id="infoPath" spellcheck="false"><button class="btn" id="infoBrowse">…</button></div>
    <div class="row"><label>Description</label><input class="inp" id="infoDesc" placeholder="optional"></div>
    ${sized?`<div class="row"><label>Size</label><div class="v" id="infoSize">${fmt(info.size)||(info.fromBrowser?'Checked when the transfer starts':'No total supplied')}</div></div>`:''}
    ${extra}${offerTools(info)}`;
  // The site chose this address, so it must not become part of the page's text.
  const thumb = $('#infoBody .thumb');
  if(thumb && /^https?:/i.test(info.thumbnail)) thumb.style.backgroundImage = `url(${JSON.stringify(info.thumbnail)})`;
  bindOffer(info);
  $$('#qual .chip').forEach(c=>c.onclick=()=>{ $$('#qual .chip').forEach(x=>x.classList.remove('on')); c.classList.add('on'); onQuality(); });
  $('#infoCat').onchange = updatePath;
  $('#infoBrowse').onclick = async()=>{ const dialog=pending, d = await call('pick_folder').catch(()=>null); if(d && pending===dialog){ pending.dirOverride=d; updatePath(); } };
  const all = $('#allItems'); if(all) all.onchange=()=>{ $$('#items input').forEach(i=>i.checked=all.checked); pickedSize(); };
  if(info.kind==='torrent') $$('#items input').forEach(i=>i.onchange=pickedSize);
  if(info.kind==='playlist'){ $$('#items input').forEach(i=>i.onchange=pickedCount); pickedCount(); }
  if(ext?.filename && single && info.kind==='file') pending.nameOverride = info.filename;
  onQuality();
}
// 1:02:03 / 4:05
function clock(s){ s = Math.round(s); const h = Math.floor(s/3600), m = Math.floor(s%3600/60), x = String(s%60).padStart(2,'0'); return h ? `${h}:${String(m).padStart(2,'0')}:${x}` : `${m}:${x}`; }
// Playlists: how many videos are ticked.
function pickedCount(){
  const info = pending?.info; if(!info || info.kind!=='playlist') return;
  const boxes = $$('#items input'), n = boxes.filter(i=>i.checked).length;
  $('#pickCount').textContent = `${n} of ${boxes.length} ticked`;
  $('#allItems').checked = n===boxes.length;
  $('#startDl').disabled = $('#later').disabled = !n;
}
// Torrents: the size of the ticked files.
function pickedSize(){
  pickedCount();
  const info = pending?.info; if(!info || info.kind!=='torrent' || !$('#infoSize')) return;
  const ticked = $$('#items input:checked').map(i=>info.torrent_files[+i.dataset.i]);
  $('#infoSize').textContent = fmt(ticked.reduce((s,f)=>s+f.size,0)) || '0 B';
  $('#startDl').disabled = $('#later').disabled = !ticked.length;
}
function torrentPicks(){
  const tf = pending.info.torrent_files;
  if(tf.length<=1) return { files: null, size: pending.info.size };
  const ticked = $$('#items input:checked').map(i=>tf[+i.dataset.i]);
  return { files: ticked.length===tf.length ? null : ticked.map(f=>f.index), size: ticked.reduce((s,f)=>s+f.size,0) };
}
function chosenQuality(){ return $('#qual .chip.on')?.dataset.q || null; }
function onQuality(){
  const info = pending.info, q = chosenQuality();
  if(q && info.kind!=='playlist'){
    const isAudio = q==='mp3'||q==='m4a';
    $('#infoCat').value = isAudio ? 'Music' : 'Video';
    const qq = info.qualities.find(x=>'v'+x.height===q);
    const size = isAudio ? (q==='mp3' ? null : info.audio_size) : qq?.size;
    if($('#infoSize')) $('#infoSize').textContent = size ? 'About '+fmt(size) : 'Checked when the transfer starts';
  } else if(q && info.kind==='playlist'){ $('#infoCat').value = (q==='mp3'||q==='m4a') ? 'Music' : 'Video'; }
  updatePath();
}
function splitPath(path){
  const i=Math.max(path.lastIndexOf('\\'),path.lastIndexOf('/'));
  return [path.slice(0,i+1),path.slice(i+1)];
}
async function updatePath(){
  const dialog=pending;
  const info = pending.info, cat = $('#infoCat').value;
  const seq = dialog.pathSeq = (dialog.pathSeq||0)+1;
  const dir = pending.dirOverride || await call('dir_for',{category:cat});
  if(dialog!==pending || seq!==dialog.pathSeq) return;
  const q = chosenQuality();
  let name = pending.nameOverride || info.filename || '';
  if(info.kind==='media'){ const base = name.replace(/\.[^.]+$/,''); name = base + (q==='mp3'?'.mp3':q==='m4a'?'.m4a':'.mp4'); }
  const sep = dir.includes('\\') ? '\\' : '/';
  const folder = dir.replace(/[\\/]$/,'');
  const input = $('#infoPath');
  input.value = (info.kind==='file'||info.kind==='media') ? folder + sep + name
    : folder + ((info.kind==='playlist' || (info.kind==='torrent' && info.torrent_files.length>1)) ? sep + info.title.replace(/[<>:"/\\|?*]/g,'_') : '');
  dialog.folder=folder;
  input.oninput=()=>{
    if(dialog!==pending) return;
    dialog.pathSeq++;
    if(info.kind==='file'||info.kind==='media'){
      const [parent,filename]=splitPath(input.value);
      if(parent.replace(/[\\/]$/,'')!==dialog.folder) dialog.dirOverride=parent;
      dialog.nameOverride=filename;
    } else dialog.dirOverride=input.value;
  };
}
// A choice such as 'v1080' as [quality, audio].
const wanted = q => [q?.startsWith('v') ? +q.slice(1) : q==='best' ? 8640 : null, q==='mp3'||q==='m4a' ? q : null];
async function addFromInfo(start){
  const info = pending.info; if(!info || info.kind==='error') return;
  const q = chosenQuality(), path = $('#infoPath').value.trim(), cat = $('#infoCat').value, desc = $('#infoDesc').value;
  const [quality, audio] = wanted(q);
  let ids;
  if(!path) throw Error('Choose a destination first.');
  const base = { token: pending.token, category: cat, start, description: desc, site: info.site, quality, audio };
  if(info.kind==='file' || info.kind==='media'){
    const [dir, name] = splitPath(path);
    if(!dir || !name || /[<>:"|?*\x00-\x1f]|[. ]$/.test(name) || !/^(?:[a-z]:[\\/]|\\\\|\/)/i.test(dir))
      throw Error('Enter a full folder path and a valid filename.');
    ids = await call('add_download', { req: { ...base, url: info.url, kind: info.kind, name, dir, size: info.size, resumable: !!info.resumable, page: !!info.page } });
  } else if(info.kind==='playlist'){
    const picked = $$('#items input:checked').map(i=>info.entries[+i.dataset.i]);
    for(const e of picked) await call('add_download', { req: { ...base, url: e.url, kind: 'media', name: e.title.replace(/[<>:"/\\|?*]/g,'_') + (audio?'.'+audio:'.mp4'), dir: path } });
  } else if(info.kind==='torrent'){
    const { files, size } = torrentPicks();
    // A multi-file torrent makes its own folder: pass the folder above it.
    let dir = path; const folder = info.title.replace(/[<>:"/\\|?*]/g,'_');
    if(info.torrent_files.length>1 && (dir.endsWith('\\'+folder) || dir.endsWith('/'+folder))) dir = dir.slice(0, -folder.length-1);
    ids = await call('add_download', { req: { ...base, url: info.url, kind: 'torrent', name: info.title, dir, size, resumable: true, files, source: info.source } });
  } else if(info.kind==='images'){
    await call('add_download', { req: { ...base, url: info.url, kind: 'images', name: info.title, dir: path } });
  } else if(info.kind==='files'){
    const picked = $$('#items input:checked').map(i=>info.files[+i.dataset.i]);
    for(const f of picked){
      const d = pending.dirOverride || await call('dir_for',{category:f.category});
      await call('add_download', { req: { ...base, category: f.category, url: f.url, kind: 'file', name: f.name, dir: d, page: !!f.page } });
    }
  }
  pending.saving=false;
  hide('#dInfo'); await refresh();
  const id=Array.isArray(ids) ? ids[0] : ids;
  if(start && id!=null && !pending && byId(id)){ selected=new Set([id]); openProg(id); }
}
async function submitInfo(start){
  const dialog=pending;
  if(!dialog?.info || dialog.saving || dialog.info.kind==='error') return;
  dialog.saving=true;
  $('#startDl').disabled=$('#later').disabled=true;
  try {await addFromInfo(start)}
  catch(e){dialog.saving=false;$('#startDl').disabled=$('#later').disabled=false;saveError(e)}
}
$('#startDl').onclick=()=>submitInfo(true);
$('#later').onclick=()=>submitInfo(false);

/* ---------- Site Grabber ---------- */
const GRAB_TYPES = {
  Documents: 'pdf doc docx ppt pptx xls xlsx odt epub txt rtf',
  Archives: 'zip rar 7z tgz gz iso',
  Programs: 'exe msi msix apk dmg deb',
  Video: 'mp4 mkv webm avi mov m4v',
  Audio: 'mp3 m4a flac wav ogg opus',
  Images: 'jpg jpeg png gif webp avif',
};
let grab = { files: [], state: 'form' };
function grabView(state){
  grab.state = state;
  $('#gForm').style.display = state==='form' ? '' : 'none';
  $('#gRun').style.display = state==='run' ? '' : 'none';
  $('#gDone').style.display = state==='done' ? '' : 'none';
  const b = $('#gBtns');
  if(state==='form') b.innerHTML = `<button class="btn" data-g="close">Cancel</button><button class="btn pri" data-g="go">Start</button>`;
  if(state==='run') b.innerHTML = `<button class="btn" data-g="stop">Stop and show what's found</button>`;
  if(state==='done') b.innerHTML = `<button class="btn" data-g="back">&lt;&lt; Change search</button><span style="flex:1"></span><button class="btn" data-g="later" id="gLater">Download Later</button><button class="btn pri" data-g="start" id="gStartDl">Start Download</button>`;
  $$('#gBtns [data-g]').forEach(x=>x.onclick=()=>grabAct(x.dataset.g));
  center($('#dGrab'));
}
function openGrab(start){
  if(!$('#gTypes').children.length){
    $('#gTypes').innerHTML = Object.entries(GRAB_TYPES).map(([k,v])=>`<span class="chip ${k==='Documents'?'on':''}" data-t="${k}" title="${v.replace(/ /g,', ')}">${k}</span>`).join('');
    $$('#gTypes .chip').forEach(c=>c.onclick=()=>c.classList.toggle('on'));
  }
  if(grab.state!=='run'){
    if(start) $('#gStart').value = start;
    else if(!$('#gStart').value && pending?.info?.url) $('#gStart').value = pending.info.url;
    grabView(grab.state==='done' ? 'done' : 'form');
  }
  show('#dGrab'); if(grab.state==='form') $('#gStart').focus();
}
async function grabAct(a){
  if(a==='close') return hide('#dGrab');
  if(a==='back') return grabView('form');
  if(a==='stop'){ $('#gBtns button').disabled = true; return call('grab_stop'); }
  if(a==='go'){
    const start = $('#gStart').value.trim();
    if(!start){ $('#gStart').focus(); return; }
    const exts = [...$$('#gTypes .chip.on').flatMap(c=>GRAB_TYPES[c.dataset.t].split(' ')), ...$('#gMore').value.split(/[\s,;]+/)].filter(Boolean);
    if(!exts.length) return message('Site Grabber', 'Pick at least one file type.');
    grab.files = []; $('#gCount').textContent = 'Starting…'; $('#gNow').textContent = start;
    grabView('run');
    try {
      await call('grab_start', { req: { start, depth: +$('#gDepth').value, same_site: $('#gSite').checked, same_folder: $('#gFolder').checked, exts, max_pages: +$('#gMax').value || 500 } });
    } catch(e){ grabView('form'); message('Site Grabber', esc(String(e))); }
    return;
  }
  if(a==='start' || a==='later'){
    const picked = $$('#gItems input:checked').map(i=>grab.files[+i.dataset.i]);
    if(!picked.length) return;
    $$('#gBtns button').forEach(b=>b.disabled=true);
    const dir = $('#gDir').value.trim();
    for(const f of picked){
      const d = dir || await call('dir_for',{category:f.category});
      await call('add_download', { req: { url: f.url, kind: 'file', name: f.name, dir: d, category: f.category, start: a==='start', description: 'Site Grabber: '+f.page, site: new URL(f.url).hostname } });
    }
    hide('#dGrab'); grab = { files: [], state: 'form' }; await refresh();
    toast('Site Grabber', `${picked.length} file${picked.length===1?'':'s'} added${a==='start'?'':' (not started)'}`);
  }
}
function grabPicked(){
  const boxes = $$('#gItems label').filter(l=>l.style.display!=='none').map(l=>l.querySelector('input'));
  const n = $$('#gItems input:checked').length;
  $('#gPicked').textContent = `${n} of ${grab.files.length} ticked`;
  $('#gAll').checked = boxes.length && boxes.every(i=>i.checked);
  if($('#gStartDl')) $('#gStartDl').disabled = $('#gLater').disabled = !n;
}
on('grab-progress', p=>{
  if(grab.state!=='run') return;
  $('#gCount').textContent = `Read ${p.pages} page${p.pages===1?'':'s'}${p.waiting?`, ${p.waiting} waiting`:''} · found ${p.files} file${p.files===1?'':'s'}`;
  if(p.current) $('#gNow').textContent = p.current;
});
on('grab-done', r=>{
  if(grab.state!=='run') return;
  if(r.error){ grabView('form'); return message('Site Grabber', esc(r.error)); }
  grab.files = r.files;
  $('#gSummary').textContent = `${r.files.length} file${r.files.length===1?'':'s'} on ${r.pages} page${r.pages===1?'':'s'}${r.stopped?' (stopped early)':''}`;
  $('#gItems').innerHTML = r.files.length ? r.files.map((f,i)=>`<label title="${esc(f.url)}"><input type="checkbox" checked data-i="${i}"><span>${esc(f.name)}</span><small>${esc(f.ext.toUpperCase())}</small></label>`).join('')
    : `<div class="muted" style="padding:10px">Nothing of those types was found. Try more levels deep or other file types.</div>`;
  $('#gDir').value = ''; $('#gDir').placeholder = 'each into its category folder'; $('#gFilter').value = '';
  $$('#gItems input').forEach(i=>i.onchange=grabPicked);
  grabView('done'); grabPicked();
});
$('#gAll').onchange = ()=>{ $$('#gItems label').filter(l=>l.style.display!=='none').forEach(l=>l.querySelector('input').checked=$('#gAll').checked); grabPicked(); };
$('#gFilter').oninput = ()=>{
  const q = $('#gFilter').value.trim().toLowerCase();
  $$('#gItems label').forEach(l=>{ const hit = !q || l.textContent.toLowerCase().includes(q); l.style.display = hit?'':'none'; l.querySelector('input').checked = hit; });
  grabPicked();
};
$('#gBrowse').onclick = async()=>{ const d = await call('pick_folder').catch(()=>null); if(d) $('#gDir').value = d; };
$('#gStart').onkeydown = e=>{ if(e.key==='Enter') grabAct('go'); };

/* ---------- actions ---------- */
async function act(a){
  closeMenus();
  const ids = [...selected], j = sel1();
  switch(a){
    case 'add': return askUrl();
    case 'grab': return openGrab();
    case 'torrent': { const f = await call('pick_torrent').catch(()=>null); if(f) openInfo(f); return; }
    case 'paste': { const t = await call('read_clipboard').catch(()=>''); const l = links(t||''); return l.length ? openInfo(l.join('\n')) : askUrl(); }
    case 'resume': await call('resume',{ids}); break;
    case 'stop': await call('pause',{ids}); break;
    case 'stopall': await call('stop_all'); break;
    case 'resumeall': await call('resume',{ids: jobs.filter(j=>['paused','error'].includes(j.status)).map(j=>j.id)}); break;
    case 'startq': await call('start_queue'); break;
    case 'stopq': await call('stop_queue'); break;
    case 'delete': if(ids.length) await call('remove',{ids, deleteFiles:false}); break;
    case 'deletefile': if(ids.length && confirm(`Delete ${ids.length} download(s) and their files from disk?`)) await call('remove',{ids, deleteFiles:true}); break;
    case 'deldone': await call('remove_done'); break;
    case 'open': if(j) j.status==='done' ? call('open_file',{id:j.id}) : openProg(j.id); return;
    case 'folder': if(j) call('open_folder',{id:j.id}); return;
    case 'copy': if(j) navigator.clipboard?.writeText(j.url); return;
    case 'props': if(j) openProg(j.id); return;
    case 'options': return openOptions();
    case 'dark':
      settings.dark=!settings.dark; applyTheme();
      try { await call('save_settings',{s:settings}) }
      catch(e){settings=await call('get_settings');applyTheme();saveError(e)}
      return;
    case 'side': $('#side').style.display = $('#side').style.display==='none' ? '' : 'none'; return;
    case 'quit': return call('quit');
    case 'ext': {
      const code=await call('pairing_code');
      return message('Browser extension', `Load <b>%LOCALAPPDATA%\\anydl\\extension</b> with Load unpacked in Chrome or Edge. Check that Loaded from points to that folder. After an update, verify that the popup shows the same version as the app. Open the extension popup and choose <b>Pair with desktop app</b>.<br><br>Copy this private code into the popup. Keep it secret.<br><input readonly style="width:100%" value="${esc(code)}" id="pairCode">`);
    }
    case 'about': return call('app_version').catch(()=>'').then(v=>message('About anydl', `<b>anydl</b> ${esc(String(v))} — a free, open-source download manager.<br>Video, audio and galleries use yt-dlp, FFmpeg, Deno and gallery-dl, separate programs you can install in Options → Media tools.<br>License texts are in the <b>licenses</b> folder where anydl is installed.`));
  }
  refresh();
}
$$('[data-act]').forEach(el=>el.addEventListener('click', ()=>act(el.dataset.act)));

/* menus */
function closeMenus(){ $$('#menu>div').forEach(m=>m.classList.remove('open')); $('#ctx').style.display='none'; }
$$('#menu>div>span').forEach(s=>s.onclick=e=>{ const m=s.parentElement, was=m.classList.contains('open'); closeMenus(); if(!was) m.classList.add('open'); e.stopPropagation(); });
$$('#menu>div>span').forEach(s=>s.onmouseenter=()=>{ if($$('#menu>div.open').length){ closeMenus(); s.parentElement.classList.add('open'); } });
// Selecting a row replaces it on mousedown, so its click may never fire.
// Dismiss first, without consuming the press intended for the next row.
document.addEventListener('pointerdown', e=>{
  if(e.target.closest('#ctx')) return;
  if(e.target.closest('#menu')) $('#ctx').style.display='none';
  else closeMenus();
},true);
addEventListener('blur',closeMenus);
$('#scroll').onscroll=closeMenus;
function showCtx(x,y){
  closeMenus();
  const c=$('#ctx');
  c.style.display='block';
  c.style.left=Math.max(0,Math.min(x,innerWidth-c.offsetWidth-6))+'px';
  c.style.top=Math.max(0,Math.min(y,innerHeight-c.offsetHeight-6))+'px';
}

/* keyboard */
document.addEventListener('keydown', e=>{
  const typing = e.target.matches('input,select,textarea');
  if(e.key==='Escape'){
    if($('#ctx').style.display==='block' || $('#menu>div.open')){ closeMenus(); return; }
    const open=$$('.dlg.show');
    if(open.length) hide('#'+open[open.length-1].id);
    return;
  }
  if(typing || pending) return;
  if(e.ctrlKey && e.key.toLowerCase()==='n'){ e.preventDefault(); act('add'); }
  if(e.ctrlKey && e.key.toLowerCase()==='o'){ e.preventDefault(); act('torrent'); }
  if(e.ctrlKey && e.key.toLowerCase()==='g'){ e.preventDefault(); act('grab'); }
  if(e.ctrlKey && e.key.toLowerCase()==='a'){ e.preventDefault(); selected=new Set(visible().map(j=>j.id)); render(); }
  if(e.key==='Delete') act('delete');
  if(e.key==='Enter' && sel1()) act('open');
});
document.addEventListener('paste', e=>{
  if(e.target.matches('input,textarea')) return;
  const t = e.clipboardData.getData('text'); const l = links(t);
  if(l.length){ e.preventDefault(); openInfo(l.join('\n')); }
});

/* ---------- options ---------- */
function applyTheme(){ document.documentElement.classList.toggle('dark', !!settings.dark); $('#sClip').textContent = settings.clipboard_watch ? 'on' : 'off'; $('#sClip').style.color = settings.clipboard_watch ? 'var(--ok)' : 'var(--muted)'; }
function openOptions(){
  const s = settings;
  $('#oDir').value = s.download_dir; $('#oCat').checked = s.category_folders; $('#oPar').value = s.max_parallel; $('#oConns').value = s.max_conns;
  $('#oLimit').value = s.speed_limit_kb; $('#oQual').value = s.default_quality || 0; $('#oClip').checked = s.clipboard_watch; $('#oTray').checked = s.close_to_tray; $('#oDark').checked = s.dark; $('#oBoot').checked = s.start_with_windows !== false;
  $('#oUpnp').checked = !!s.upnp; $('#oAuto').checked = s.auto_update !== false; $('#oDone').checked = s.show_finished !== false;
  showMagnet(); showYtdlp(); showApp(); toolsSummary();
  show('#dOpts');
}
// anydl itself: a new version installs while the window is closed, or on Exit.
function appText(s){
  return `Version ${s.current}` + (s.ready ? ` · ${s.ready} is ready` : s.error ? ` · ${s.error}` : s.checked ? ' · up to date' : '');
}
let newsLater = null; // the version the user put off, until anydl starts again
async function showApp(checking){
  const s = await call(checking ? 'check_app_update' : 'app_update_status').catch(()=>null);
  if(!s) return;
  $('#oApp').textContent = appText(s);
  $('#oAppNow').textContent = s.ready ? 'Update now' : 'Check now';
  $('#appUpdate').hidden = !s.ready;
  $('#appUpdate').textContent = `Update to ${s.ready}`;
  $('#news').hidden = !s.ready || newsLater===s.ready;
  $('#newsTitle').textContent = `anydl ${s.ready} is ready`;
  $('#newsText').textContent = s.waiting ? 'It installs when your downloads are finished.' : 'It takes a few seconds. Your downloads and settings stay.';
  $('#newsGo').hidden = !!s.waiting;
  return s;
}
async function installApp(){
  if(await call('install_app_update').catch(()=>false)) toast('anydl will update soon', 'It waits until your downloads are finished.');
  setTimeout(showApp, 1500);
}
$('#appUpdate').onclick = $('#newsGo').onclick = installApp;
$('#newsWhat').onclick = ()=>call('update_notes');
$('#newsLater').onclick = async()=>{ newsLater = (await call('app_update_status')).ready; showApp(); };
$('#oAppNow').onclick = async()=>{
  const b = $('#oAppNow');
  if(b.textContent==='Update now'){ hide('#dOpts'); return installApp(); }
  b.disabled = true; $('#oApp').textContent = 'Looking for a newer anydl…';
  await showApp(true); b.disabled = false;
};
on('app-update-ready', ()=>showApp());
showApp().then(s=>{ if(s?.updated) toast('anydl was updated', `You now have version ${s.current}.`, 'ok'); });
// yt-dlp keeps itself current: daily, and when a site breaks.
function ytdlpText(s){
  const ago = t => { const d = Math.floor((Date.now()/1000 - t)/86400); return d<=0 ? 'today' : d===1 ? 'yesterday' : d+' days ago'; };
  return `Version ${s.version||'unknown'}` + (s.checked ? ` · checked ${ago(s.checked)}` : ' · updates itself daily') + (s.error ? ` · last check failed: ${s.error}` : '');
}
async function showYtdlp(){
  const s = await call('ytdlp_status').catch(()=>null);
  $('#oYtdlp').textContent = s ? ytdlpText(s) : 'not found';
}
$('#oYtdlpNow').onclick = async()=>{
  const b = $('#oYtdlpNow'); b.disabled = true; $('#oYtdlp').textContent = 'Checking for a newer yt-dlp…';
  const before = await call('ytdlp_status').catch(()=>null);
  const s = await call('update_ytdlp').catch(e=>({error:String(e), version: before?.version}));
  $('#oYtdlp').textContent = s.error ? ytdlpText(s) : (s.version !== before?.version ? `Updated to ${s.version}` : `${s.version} is the newest · checked today`);
  b.disabled = false;
};
// Which app Windows opens magnet links with (when anydl is closed or the extension isn't there).
async function showMagnet(){
  const p = await call('magnet_handler').catch(()=>null);
  const mine = /anydl/i.test(p||''), ask = !p || /pick an app/i.test(p);
  $('#oMagnet').textContent = mine ? 'Magnet links and .torrent files open with anydl.'
    : ask ? 'Windows asks which app opens magnet links. Choose anydl (and "Always").'
    : `Magnet links open with ${p} when anydl is closed. While anydl runs, the browser extension sends them here.`;
  $('#oMagnetSet').style.display = mine ? 'none' : '';
}
$('#oMagnetSet').onclick = ()=>{ call('open_default_apps'); toast('Windows Settings opened', 'Under "anydl", set magnet and .torrent to anydl.', '', [], 8000); };
$('#oBrowse').onclick = async()=>{ const d = await call('pick_folder').catch(()=>null); if(d) $('#oDir').value = d; };
$('#oSave').onclick = async()=>{
  settings = { ...settings, download_dir: $('#oDir').value, category_folders: $('#oCat').checked, max_parallel: +$('#oPar').value, max_conns: +$('#oConns').value,
    speed_limit_kb: Math.max(0, +$('#oLimit').value||0), default_quality: +$('#oQual').value, clipboard_watch: $('#oClip').checked, close_to_tray: $('#oTray').checked, dark: $('#oDark').checked, start_with_windows: $('#oBoot').checked, upnp: $('#oUpnp').checked, auto_update: $('#oAuto').checked, show_finished: $('#oDone').checked };
  try {await call('save_settings', { s: settings })} catch(e){settings=await call('get_settings');return saveError(e)} applyTheme(); hide('#dOpts');
};

/* ---------- toasts ---------- */
function toast(title, sub, cls='', buttons=[], ms=8000){
  const t = document.createElement('div'); t.className = 'toast '+cls;
  t.innerHTML = `<svg width="26" height="26" viewBox="0 0 24 24" style="flex:none"><rect width="24" height="24" rx="6" fill="var(--accent)"/><path d="M12 5v9m-4-4 4 4 4-4M7 18h10" stroke="#fff" stroke-width="2.2" fill="none" stroke-linecap="round"/></svg>
    <div class="t"><b>${esc(title)}</b><div title="${esc(sub)}">${esc(sub)}</div></div>`;
  for(const [label, f, pri] of buttons){ const b=document.createElement('button'); b.className='btn'+(pri?' pri':''); b.textContent=label; b.onclick=()=>{ f(); t.remove(); }; t.appendChild(b); }
  const x=document.createElement('button'); x.className='btn'; x.textContent='✕'; x.style.padding='0 8px'; x.onclick=()=>t.remove(); t.appendChild(x);
  $('#toasts').appendChild(t); setTimeout(()=>t.remove(), ms);
}
// Drop .torrent files (or a text file of links) on the window.
on('tauri://drag-drop', ev=>{ const p = (ev.paths||[]).find(x=>/\.torrent$/i.test(x)); if(p) openInfo(p); });
on('settings-changed', async()=>{ settings = await call('get_settings'); $('#oDone').checked = settings.show_finished; });
on('ytdlp-updated', v=>toast('yt-dlp updated', `Now on ${v}, so video sites keep working.`, 'ok', [], 6000));
on('clipboard-link', ev=>toast('Link copied', ev.url, '', [['Download', ()=>openInfo(ev.url), true]], 10000));
let checkingInbox=false;
// A second request may wait behind an open dialog for several minutes.
// Keep it eligible for automatic display for this entire session.
const inboxSince = Date.now()-60000;
function saveError(e){message('Could not save',esc(String(e)))}
on('save-error',saveError);
// Load problems are kept until the window asks, so none is missed.
async function startupWarnings(){ try { const w=await call('startup_warnings'); if(w && w.length) message('Your files were checked',w.map(x=>esc(String(x))).join('<br><br>')); } catch(e){} }
async function checkInbox(review=false){
  if(!T || checkingInbox || pending || $$('.dlg.show').some(d=>d.id!=='dProg')) return;
  checkingInbox=true;
  try {
    const inbox=await call('browser_inbox');
    $('#inbox').hidden = !inbox.length;
    $('#inbox').textContent = 'Browser requests ('+inbox.length+')';
    // Recover old prompts without hiding a current transfer or repeatedly
    // opening a signed URL in the background after an app update.
    const ev=review===true ? inbox.at(-1) : inbox.find(e=>e.sent*1000>=inboxSince);
    if(ev && !pending && !$$('.dlg.show').some(d=>d.id!=='dProg')) await openInfo(ev.kind==='video' && ev.pageUrl ? ev.pageUrl : ev.url,ev);
  } catch(e){saveError(e)} finally {checkingInbox=false}
}
$('#inbox').onclick=()=>checkInbox(true);
on('inbox-changed',()=>checkInbox());
on('extension-outdated',()=>toast('Old browser extension detected','Reload anydl in chrome://extensions. Use the extension folder next to the installed anydl.exe.', 'bad', [],20000));
on('external-link', ev=>{
  // From the browser extension: straight to Download File Info.
  openInfo(ev.kind==='video' && ev.pageUrl ? ev.pageUrl : ev.url, ev);
});
on('job-finished', ev=>{ refresh();
  // The Download complete window takes over from the status window.
  if(ev.what==='done' && settings.show_finished!==false){ if(progId===ev.id) hide('#dProg'); }
  else if(ev.what==='done') toast('Download complete', ev.name, 'ok', [['Open', ()=>call('open_file',{id:ev.id}), true], ['Folder', ()=>call('open_folder',{id:ev.id})]]);
  else toast('Download failed', ev.name, 'bad', [['Details', ()=>openProg(ev.id)]]);
});

/* ---------- first start ---------- */
// Asked once. All three are ticked on a new installation, but nothing is on
// until it is saved. People updating from 0.1.1 see what they already had.
async function firstStart(){
  const fresh = !settings.clipboard_watch && !settings.start_with_windows && !settings.upnp;
  $('#wClip').checked = fresh || settings.clipboard_watch; $('#wBoot').checked = fresh || settings.start_with_windows; $('#wUpnp').checked = fresh || settings.upnp;
  show('#dSetup');
  $('#wOk').onclick = async()=>{
    const next = { ...settings, clipboard_watch:$('#wClip').checked, start_with_windows:$('#wBoot').checked, upnp:$('#wUpnp').checked, setup_done:true };
    try { await call('save_settings',{s:next}); settings = next; applyTheme(); hide('#dSetup'); } catch(e){ saveError(e); }
  };
  // Closed without saving: asked again next time, and everything stays as it was.
  while($('#dSetup').classList.contains('show')) await new Promise(r=>setTimeout(r,150));
}

/* ---------- start ---------- */
(async()=>{
  settings = await call('get_settings'); applyTheme(); heads();
  await refresh(); setInterval(refresh, 500);
  await startupWarnings();
  if(!settings.setup_done) await firstStart();
  // Started by clicking a magnet link or opening a .torrent file.
  const first = await call('startup_link').catch(()=>null);
  if(first) openInfo(first);
  if(T){checkInbox();setInterval(checkInbox,5000)}
  watchDialogSizes();
})().catch(error=>message('Could not finish opening anydl',esc(String(error))));

/* ---------- fake backend for checking the UI in a browser ---------- */
function mock(cmd, a){
  const M = window.__mock ||= (()=>{ const t=Date.now()/1000|0; return { id: 10, settings: {download_dir:'C:\\Users\\you\\Downloads',category_folders:true,max_parallel:3,max_conns:32,speed_limit_kb:0,clipboard_watch:false,close_to_tray:true,dark:false,default_quality:1080,setup_done:false},
    jobs: [
      {id:1,url:'https://dl.google.com/go/go1.23.4.windows-amd64.zip',kind:'file',name:'go1.23.4.windows-amd64.zip',dir:'C:\\Users\\you\\Downloads\\Compressed',category:'Compressed',size:75917312,done:30000000,status:'running',site:'dl.google.com',added:t-60,resumable:true},
      {id:2,url:'https://www.youtube.com/watch?v=aqz-KE-bpKQ',kind:'media',name:'Big Buck Bunny 60fps 4K.mp4',dir:'C:\\Users\\you\\Downloads\\Video',path:'C:\\Users\\you\\Downloads\\Video\\Big Buck Bunny 60fps 4K.mp4',category:'Video',size:100588134,done:100588134,status:'done',site:'Youtube',added:t-3600,finished:t-3000},
      {id:3,url:'https://get.videolan.org/vlc/3.0.24/win64/vlc-3.0.24-win64.exe',kind:'file',name:'vlc-3.0.24-win64.exe',dir:'C:\\Users\\you\\Downloads\\Programs',category:'Programs',size:46242816,done:12897484,status:'paused',site:'get.videolan.org',added:t-90000,resumable:true},
      {id:4,url:'https://example.com/manual.pdf',kind:'file',name:'manual.pdf',dir:'C:\\Users\\you\\Downloads\\Documents',category:'Documents',size:0,done:0,status:'error',error:'403 Forbidden',site:'example.com',added:t-200000},
    ]}; })();
  const j = id => M.jobs.find(x=>x.id===id);
  switch(cmd){
    case 'list_downloads':
      for(const x of M.jobs) if(x.status==='running'){ x.speed = 900000+Math.random()*600000; x.conns=8; x.done=Math.min(x.size, x.done+x.speed/2);
        x.segs=[...Array(8)].map((_,i)=>{const s=x.size/8; return [i*s,(i+1)*s,i*s+s*x.done/x.size];}); x.stage='Receiving data';
        if(x.kind==='torrent'){ x.conns=23; x.stage='Downloading from 23 peers'; x.segs=[[0,140,140],[140,276135087,140+x.done*0.998],[276135087,276445467,276135087+Math.min(310380,x.done)]]; }
        if(x.done>=x.size){ x.status='done'; x.finished=Date.now()/1000|0; x.path=x.dir+'\\'+x.name; } } else { x.speed=0; x.conns=0; }
      for(const x of M.jobs) if(x.status==='queued') x.status='running';
      return Promise.resolve(structuredClone(M.jobs));
    case 'get_settings': return Promise.resolve({...M.settings});
    case 'save_settings': M.settings = a.s; return Promise.resolve();
    case 'app_update_status': case 'check_app_update': return Promise.resolve({current:'0.2.0',ready:window.__newApp||null,waiting:!!window.__newWaits,checked:true,error:null,updated:false});
    case 'tools_status': return Promise.resolve({tools:[['yt-dlp','yt-dlp','finds the video and audio on a page','GPL-3.0-or-later (packaged program)',23676803],['ffmpeg','FFmpeg','joins video with sound and makes MP3s','LGPL-3.0-or-later',82792900],['deno','Deno','runs the scripts YouTube needs','MIT',44360302],['gallery-dl','gallery-dl','finds the pictures in image galleries','GPL-2.0',23444015]].map(([id,name,purpose,license,size])=>({id,name,version:'1.0',purpose,license,size,installed:(window.__have||[]).includes(id)}))});
    case 'install_tools': return new Promise((ok,no)=>setTimeout(()=>{ if(window.__failInstall) return no('no internet'); window.__have=[...(window.__have||[]),...a.ids]; ok(); },800));
    case 'dir_for': return Promise.resolve(M.settings.download_dir + (a.category&&a.category!=='General'?'\\'+a.category:''));
    case 'look_ahead': return Promise.resolve();
    case 'inspect_link': return new Promise(r=>setTimeout(()=>r(/youtu/.test(a.url) && !a.withoutTools && !(window.__have||[]).includes('ffmpeg') ? {kind:'tools',url:a.url,needs:['yt-dlp','ffmpeg','deno']} : /moodle/.test(a.url) ? {kind:'error',url:a.url,error:'HTTP 407: the server rejected both requests. Refresh the file in Chrome and try again.'} : /youtu/.test(a.url) ? {kind:'media',url:a.url,title:'Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film',filename:'Big Buck Bunny 60fps 4K - Official Blender Foundation Short Film.mp4',category:'Video',site:'Youtube',thumbnail:null,duration:634,qualities:[{height:2160,size:640e6},{height:1440,size:330e6},{height:1080,size:190e6},{height:720,size:100e6},{height:480,size:52e6}],audio_size:30e6,entries:[],files:[],resumable:true}
      : /list=/.test(a.url) ? {kind:'playlist',url:a.url,title:'Team Fortress 2 [2010 Version]',site:'YoutubeTab',qualities:[],entries:[...Array(6)].map((_,i)=>({title:'Let\'s Play Team Fortress 2 - part '+(i+1),url:'https://youtu.be/x'+i,duration:600+i*37})),files:[],category:'Video'}
      : /^magnet:|\.torrent$/i.test(a.url) ? {kind:'torrent',url:a.url,title:'Big Buck Bunny',filename:'Big Buck Bunny',size:276446227,resumable:true,category:'Video',site:'BitTorrent',qualities:[],entries:[],files:[],source:'C:\\anydl\\torrents\\dd82.torrent',
          torrent_files:[{index:0,path:'Big Buck Bunny.en.srt',size:140},{index:1,path:'Big Buck Bunny.mp4',size:276134947},{index:2,path:'poster.jpg',size:310380}]}
      : /example/.test(a.url) ? {kind:'error',url:a.url,offer:['gallery-dl'],error:'No video, audio, images or downloadable files found on this page.'}
      : {kind:'file',url:a.url,title:'',filename:a.url.split('/').pop()||'download.bin',size:46242816,resumable:true,category:/\.exe$/.test(a.url)?'Programs':/\.zip$/.test(a.url)?'Compressed':'General',site:new URL(a.url).hostname,qualities:[],entries:[],files:[]}), 600));
    case 'add_download': { const r=a.req; M.jobs.unshift({id:++M.id,url:r.url,kind:r.kind||'file',name:r.name||r.url.split('/').pop(),dir:r.dir||M.settings.download_dir,category:r.category||'General',size:r.size||50e6,done:0,status:r.start?'queued':'later',site:r.site||'',added:Date.now()/1000|0,resumable:true}); return Promise.resolve(M.id); }
    case 'pause': a.ids.forEach(id=>{const x=j(id); if(x && ['running','queued','later'].includes(x.status)) x.status='paused';}); return Promise.resolve();
    case 'resume': a.ids.forEach(id=>{const x=j(id); if(x && ['paused','error','later'].includes(x.status)) { x.status='queued'; x.error=null; }}); return Promise.resolve();
    case 'stop_all': M.jobs.forEach(x=>{ if(['running','queued'].includes(x.status)) x.status='paused'; }); return Promise.resolve();
    case 'start_queue': M.jobs.forEach(x=>{ if(x.status==='later') x.status='queued'; }); return Promise.resolve();
    case 'stop_queue': M.jobs.forEach(x=>{ if(['running','queued'].includes(x.status)) x.status='later'; }); return Promise.resolve();
    case 'browser_file': return Promise.resolve({kind:'file',url:a.url,title:'',filename:a.filename,size:a.size,category:'Documents',site:new URL(a.url).hostname,qualities:[],entries:[],files:[],torrent_files:[]});
    case 'remove': M.jobs = M.jobs.filter(x=>!a.ids.includes(x.id)); return Promise.resolve();
    case 'remove_done': M.jobs = M.jobs.filter(x=>x.status!=='done'); return Promise.resolve();
    case 'read_clipboard': return Promise.resolve('');
    default: return Promise.resolve(null);
  }
}
