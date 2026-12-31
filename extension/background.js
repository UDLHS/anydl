'use strict';
// anydl browser extension: sends links to the anydl app running on this PC.
const APP = 'http://127.0.0.1:47321';
const version = chrome.runtime.getManifest().version;
const MEDIA_RE = /\.(m3u8|mpd|mp4|webm|mkv|mov|m4v|mp3|m4a|aac|ogg|opus|flac)(\?|#|$)/i;
const LIST_RE = /\.(m3u8|mpd)(\?|#|$)/i;
const SKIP_RE = /\.(m4s|ts|aac)(\?|#|$)|[?&](range|bytestart)=|\/seg-|\/chunk-|segment/i;

const defaults = { showButton: true, takeOver: true };
const settings = async () => ({ ...defaults, ...(await chrome.storage.local.get(Object.keys(defaults))) });

/* ---- media the page loads (so we can still help when the page link alone fails) ---- */
// Newest first, with the frame that asked: players often sit in a frame of
// another site, next to frames with ads. Chrome stops this worker when it is
// idle, so the list is kept in the session store too (memory only).
const sniffed = new Map(); // tabId -> [{url, frame}]
const restored = (async () => {
  const saved = (await chrome.storage.session?.get('sniffed'))?.sniffed || {};
  for (const [tab, list] of Object.entries(saved)) sniffed.set(+tab, [...(sniffed.get(+tab) || []), ...list]);
})().catch(() => {});
let saving = 0;
function changed() {
  if (saving || !chrome.storage.session) return;
  saving = setTimeout(async () => {
    await restored;
    saving = 0;
    chrome.storage.session.set({ sniffed: Object.fromEntries(sniffed) }).catch(() => {});
  }, 300);
}
async function remember(tabId, frame, url, list) {
  if (tabId < 0 || !/^https?:/.test(url) || (!list && SKIP_RE.test(url))) return;
  await restored;
  const seen = (sniffed.get(tabId) || []).filter(m => m.url !== url);
  sniffed.set(tabId, [{ url, frame }, ...seen].slice(0, 30));
  changed();
}
/** Media of a frame, best guess first: its own, then the rest of the tab's. */
async function mediaIn(tabId, frame) {
  await restored;
  const all = sniffed.get(tabId) || [];
  return [...all.filter(m => m.frame === frame), ...all.filter(m => m.frame !== frame)].map(m => m.url);
}
chrome.webRequest.onHeadersReceived.addListener(d => {
  const header = name => (d.responseHeaders || []).find(h => h.name.toLowerCase() === name)?.value || '';
  const ct = header('content-type');
  const list = LIST_RE.test(d.url) || /mpegurl|dash\+xml/i.test(ct);
  if (list || MEDIA_RE.test(d.url) || /^(video|audio)\//i.test(ct)) remember(d.tabId, d.frameId, d.url, list);
}, { urls: ['<all_urls>'], types: ['media', 'xmlhttprequest', 'other'] }, ['responseHeaders']);
// Another page in the tab or frame: what the old one played is over.
chrome.webRequest.onHeadersReceived.addListener(async d => {
  const header = name => (d.responseHeaders || []).find(h => h.name.toLowerCase() === name)?.value || '';
  // Redirects and downloads leave the page where it is.
  if (d.statusCode === 204 || (d.statusCode >= 300 && d.statusCode < 400)) return;
  if (!/html/i.test(header('content-type')) || /^\s*attachment/i.test(header('content-disposition'))) return;
  await restored;
  const left = d.type === 'main_frame' ? [] : (sniffed.get(d.tabId) || []).filter(m => m.frame !== d.frameId);
  if (left.length) sniffed.set(d.tabId, left); else sniffed.delete(d.tabId);
  changed();
}, { urls: ['<all_urls>'], types: ['main_frame', 'sub_frame'] }, ['responseHeaders']);
chrome.tabs.onRemoved.addListener(async id => { await restored; sniffed.delete(id); changed(); });

/* ---- talking to the app ---- */
const protectedStorage = chrome.storage.local.setAccessLevel({accessLevel:'TRUSTED_CONTEXTS'});
async function exchange(route, payload, ms = 5000) {
  await protectedStorage;
  const { pairing } = await chrome.storage.local.get('pairing');
  if (!/^[a-f0-9]{64}$/.test(pairing || '')) throw new Error('Pair anydl first');
  const bytes = Uint8Array.from(pairing.match(/../g), s=>parseInt(s,16));
  const key = await crypto.subtle.importKey('raw',bytes,'AES-GCM',false,['encrypt','decrypt']);
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const enc = new TextEncoder();
  const body = enc.encode(JSON.stringify({...payload, sent:Math.floor(Date.now()/1000)}));
  const ciphertext = await crypto.subtle.encrypt({name:'AES-GCM',iv,additionalData:enc.encode(route)},key,body);
  const wire = new Uint8Array(12+ciphertext.byteLength);
  wire.set(iv); wire.set(new Uint8Array(ciphertext),12);
  const response = await fetch(APP+'/'+route,{method:'POST',body:wire,redirect:'error',
    credentials:'omit',cache:'no-store',signal:AbortSignal.timeout(ms)});
  if(!response.ok || Number(response.headers.get('content-length'))>512) throw new Error('Request refused');
  const reply = Uint8Array.from(await response.json());
  const proof = new Uint8Array(await crypto.subtle.decrypt({name:'AES-GCM',iv:reply.slice(0,12),
    additionalData:enc.encode('receipt')},key,reply.slice(12)));
  const data = ['watch','version'].includes(route);
  if((data ? proof.length<=12 : proof.length!==12) || !iv.every((v,i)=>v===proof[i])) throw new Error('Invalid receipt');
  // Same 52-bit inbox key as bridge::accept. Only a verified receipt
  // permits Chrome to give up its copy.
  if (route === 'add') return iv.slice(0,6).reduce((n,b)=>256*n+b,0)*16 + (iv[6]>>>4);
  return new TextDecoder().decode(proof.slice(12));
}
async function appRunning(ms) {
  try { await exchange('ping',{},ms); return true; } catch { return false; }
}

async function cookiesFor(...urls) {
  const all = new Map();
  for (const u of urls.filter(u => u && /^https?:/.test(u))) {
    try {
      for (const c of await chrome.cookies.getAll({ url: u })) all.set(c.domain + '|' + c.path + '|' + c.name, c);
    } catch { /* no access to this site's cookies */ }
  }
  return [...all.values()].map(c => ({
    domain: c.domain, name: c.name, value: c.value, path: c.path, secure: c.secure,
    httpOnly: c.httpOnly, hostOnly: c.hostOnly, expirationDate: c.expirationDate,
  }));
}

/** Send a link to anydl. Returns {ok} or {error}. */
async function send(link) {
  active++; // no reload meanwhile
  try { return await hand(link); } finally { active--; }
}
async function hand({ url, pageUrl, referer, title, filename, size, kind, tabId, frame = 0, video }) {
  const media = tabId != null ? await mediaIn(tabId, frame) : [];
  const body = {
    url, pageUrl, referer: referer || pageUrl, title, filename, size, kind, video, version,
    // Some sites end a session that shows up under another browser name.
    userAgent: navigator.userAgent,
    sniffed: media,
    // On unless turned off in the popup: signed in here means signed in there.
    cookies: (await chrome.storage.local.get('shareCookies')).shareCookies === false ? [] : await cookiesFor(url, kind==='download' ? null : pageUrl, ...(kind==='video' && !video ? media.slice(0, 3) : [])),
  };
  try {
    const token = await exchange('add',body);
    flash('✓', '#2e9e4f');
    return { ok: true, token };
  } catch {
    flash('!', '#d64545');
    return { error: 'anydl isn\'t running. Start the anydl app, then try again.' };
  }
}

function flash(text, color) {
  chrome.action.setBadgeBackgroundColor({ color });
  chrome.action.setBadgeText({ text });
  setTimeout(() => chrome.action.setBadgeText({ text: '' }), 3000);
}

/* ---- the Download button on videos ---- */
chrome.runtime.onMessage.addListener((msg, sender, reply) => {
  if (msg.type === 'video') {
    // In a player's frame the name of the video is on the page around it.
    const title = sender.frameId && !msg.video && sender.tab?.title || msg.title;
    send({ url: msg.src || msg.pageUrl, pageUrl: msg.pageUrl, title, video: msg.video, kind: 'video', tabId: sender.tab?.id, frame: sender.frameId }).then(reply);
    return true;
  }
  if (msg.type === 'magnet') {
    // A clicked magnet link: anydl takes it if it's running, else the page's
    // normal handler (another torrent app) gets it back.
    (async () => {
      const s = await settings();
      if (!s.takeOver || !(await appRunning())) return reply({ taken: false });
      const r = await send({ url: msg.url, pageUrl: msg.pageUrl, title: msg.title, kind: 'link', tabId: sender.tab?.id });
      reply({ taken: !!r.ok });
    })();
    return true;
  }
  if (msg.type === 'settings') { settings().then(reply); return true; }
  if (msg.type === 'status') {
    exchange('version',{}).then(desktop => reply({ok:desktop===version,desktop,version}))
      .catch(async () => reply({ok:false,desktop:await appRunning() ? 'older' : null,version}));
    return true;
  }
});

/* ---- right-click menu ---- */
chrome.runtime.onInstalled.addListener(() => {
  chrome.contextMenus.removeAll(() => {
    chrome.contextMenus.create({ id: 'link', title: 'Download with anydl', contexts: ['link'] });
    chrome.contextMenus.create({ id: 'media', title: 'Download this video/audio with anydl', contexts: ['video', 'audio'] });
    chrome.contextMenus.create({ id: 'image', title: 'Download image with anydl', contexts: ['image'] });
    chrome.contextMenus.create({ id: 'page', title: 'Download from this page with anydl', contexts: ['page'] });
  });
});
chrome.contextMenus.onClicked.addListener((info, tab) => {
  const media = info.menuItemId === 'media';
  const pageUrl = (media && info.frameUrl) || info.pageUrl || tab?.url;
  const url = {
    link: info.linkUrl,
    media: /^https?:/.test(info.srcUrl || '') ? info.srcUrl : pageUrl,
    image: info.srcUrl,
    page: pageUrl,
  }[info.menuItemId];
  if (url) send({ url, pageUrl, title: tab?.title, kind: media ? 'video' : 'link', tabId: tab?.id, frame: info.frameId });
});

/* ---- take over browser downloads ---- */
// DownloadItem lacks the request method. Keep a short-lived, bounded record
// of non-GETs only. Never request form data or save it to disk.
const nonGet = new Map();
chrome.webRequest.onBeforeRequest.addListener(({method,url}) => {
  if (method === 'GET' || method === 'HEAD' || url.startsWith(APP+'/')) return;
  nonGet.delete(url);
  nonGet.set(url,Date.now());
  while (nonGet.size > 256) nonGet.delete(nonGet.keys().next().value);
}, {urls:['http://*/*','https://*/*']});
const formRequest = url => Date.now() - nonGet.get(url?.split('#')[0]) < 120000;

let active = 0;
async function checkUpdate() {
  try {
    const disk = await (await fetch(chrome.runtime.getURL('manifest.json'),{cache:'no-store'})).json();
    if (!active && disk.version !== version && disk.version === await exchange('version',{})) {
      if (!active) chrome.runtime.reload();
    }
  } catch { /* offline or not paired */ }
}
chrome.runtime.onStartup.addListener(checkUpdate);
// anydl updates itself, also while the browser is open. Chrome starts this
// script again and again, so look then, but not while it was started for work.
setTimeout(checkUpdate, 10000);

// Chrome holds filename determination for a limited time. Release it on
// refusal, a bad receipt, slow startup, or a failed desktop connection.
chrome.downloads.onDeterminingFilename.addListener((item, suggest) => {
  active++;
  takeOver(item).catch(() => {}).finally(() => {
    try { suggest(); } catch { /* already cancelled */ }
    if (!--active) checkUpdate();
  });
  return true;
});

const delay = ms => new Promise(resolve => setTimeout(resolve,ms));
async function monitor(token,url) {
  // While the service worker is alive, an explicit late failure can restart
  // an ordinary GET in Chrome. Never retry on a user pause/cancel or lost IPC.
  for (;;) {
    await delay(2500);
    const state = await exchange('watch',{token});
    if (state === 'failed') {
      await chrome.downloads.download({url,conflictAction:'uniquify'});
      return;
    }
    if (!['confirming','waiting','receiving'].includes(state)) return;
  }
}

async function takeOver(item) {
  const deadline = Date.now()+9000;
  const url = item.finalUrl || item.url;
  if (!/^https?:/.test(url) || item.state !== 'in_progress' || item.paused ||
      item.byExtensionId === chrome.runtime.id || formRequest(item.url) || formRequest(url) ||
      (item.danger && item.danger !== 'safe') || !(await settings()).takeOver) return;
  const filename = (item.filename || '').split(/[\\/]/).pop();
  if (!filename || /\.(torrent|m3u8|mpd|html?)$/i.test(filename)) return;
  if (!/^[a-f0-9]{64}$/.test((await chrome.storage.local.get('pairing')).pairing || '')) return;
  const size = [item.fileSize, item.totalBytes].find(n => n > 0 && Number.isSafeInteger(n));
  let owned = false, paused = false;
  try {
    const result = await send({url,pageUrl:item.referrer,referer:item.referrer,filename,size,kind:'download'});
    if (!result.ok) {
      exchange('version',{}).then(desktop=>{
        if (desktop!==version) {
          chrome.action.setTitle({title:'anydl version mismatch. Load the extension folder next to the installed anydl.exe.'});
          chrome.action.setBadgeText({text:'UP'});
        }
      }).catch(()=>{});
      return;
    }
    const {token} = result;
    // Keep the original available for early failures. Filename determination
    // has a deadline but the user's confirmation must never have one.
    try { await chrome.downloads.pause(item.id); paused = true; } catch { /* cannot pause */ }
    let state = 'confirming';
    while (Date.now() < deadline) {
      try {
        state = await exchange('watch',{token},Math.min(1500,Math.max(1,deadline-Date.now())));
      } catch { break; } // the encrypted inbox already owns the request
      if (state === 'failed') return;
      if (!['confirming','waiting'].includes(state)) break;
      await delay(state === 'confirming' ? 400 : 150);
    }
    const [latest] = await chrome.downloads.search({id:item.id});
    if (latest?.state !== 'in_progress' || (latest.paused && !paused)) return;
    await chrome.downloads.cancel(item.id);
    owned = true;
    if (['confirming','waiting','receiving'].includes(state)) monitor(token,url).catch(()=>{});
  } finally {
    if (!owned && paused) await chrome.downloads.resume(item.id).catch(()=>{});
  }
}
