'use strict';
// anydl browser extension: sends links to the anydl app running on this PC.
const APP = 'http://127.0.0.1:47321';
const MEDIA_RE = /\.(m3u8|mpd|mp4|webm|mkv|mov|m4v|mp3|m4a|aac|ogg|opus|flac)(\?|#|$)/i;
const SKIP_RE = /\.(m4s|ts|aac)(\?|#|$)|[?&](range|bytestart)=|\/seg-|\/chunk-|segment/i;

const defaults = { showButton: true, takeOver: true };
const settings = async () => ({ ...defaults, ...(await chrome.storage.local.get(Object.keys(defaults))) });

/* ---- media the page loads (so we can still help when the page link alone fails) ---- */
const sniffed = new Map(); // tabId -> [urls]
function remember(tabId, url) {
  if (tabId < 0 || !/^https?:/.test(url) || SKIP_RE.test(url)) return;
  const list = sniffed.get(tabId) || [];
  if (!list.includes(url)) { list.unshift(url); sniffed.set(tabId, list.slice(0, 30)); }
}
chrome.webRequest.onHeadersReceived.addListener(d => {
  const ct = (d.responseHeaders || []).find(h => h.name.toLowerCase() === 'content-type')?.value || '';
  if (MEDIA_RE.test(d.url) || /^(video|audio)\/|mpegurl|dash\+xml/i.test(ct)) remember(d.tabId, d.url);
}, { urls: ['<all_urls>'], types: ['media', 'xmlhttprequest', 'other'] }, ['responseHeaders']);
chrome.tabs.onRemoved.addListener(id => sniffed.delete(id));
chrome.tabs.onUpdated.addListener((id, info) => { if (info.url) sniffed.delete(id); });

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
  if(proof.length!==12 || !proof.every((v,i)=>v===iv[i])) throw new Error('Invalid receipt');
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
async function send({ url, pageUrl, referer, title, filename, size, kind, tabId }) {
  const body = {
    url, pageUrl, referer: referer || pageUrl, title, filename, size, kind,
    // Some sites end a session that shows up under another browser name.
    userAgent: navigator.userAgent,
    sniffed: tabId != null ? (sniffed.get(tabId) || []) : [],
    // On unless turned off in the popup: signed in here means signed in there.
    cookies: (await chrome.storage.local.get('shareCookies')).shareCookies === false ? [] : await cookiesFor(url, pageUrl),
  };
  try {
    await exchange('add',body);
    flash('✓', '#2e9e4f');
    return { ok: true };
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
    send({ url: msg.src || msg.pageUrl, pageUrl: msg.pageUrl, title: msg.title, kind: 'video', tabId: sender.tab?.id }).then(reply);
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
  if (msg.type === 'status') { appRunning().then(ok => reply({ ok })); return true; }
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
  const pageUrl = info.pageUrl || tab?.url;
  const url = {
    link: info.linkUrl,
    media: /^https?:/.test(info.srcUrl || '') ? info.srcUrl : pageUrl,
    image: info.srcUrl,
    page: pageUrl,
  }[info.menuItemId];
  if (url) send({ url, pageUrl, title: tab?.title, kind: info.menuItemId === 'media' ? 'video' : 'link', tabId: tab?.id });
});

/* ---- take over browser downloads ---- */
// Chrome waits here before it picks a name or shows "Save As", so a download
// that anydl takes never opens Chrome's own window.
chrome.downloads.onDeterminingFilename.addListener((item, suggest) => {
  takeOver(item).catch(() => {}).finally(() => { try { suggest(); } catch { /* already cancelled */ } });
  return true;
});
async function takeOver(item) {
  const s = await settings();
  const url = item.finalUrl || item.url;
  if (!s.takeOver || !/^https?:/.test(url) || item.state !== 'in_progress' || item.paused) return;
  // anydl answers at once when it runs; Windows needs seconds to say it doesn't.
  if (!(await appRunning(800))) return;
  const filename = (item.filename || '').split(/[\\/]/).pop() || undefined;
  const size = [item.fileSize, item.totalBytes].find(n => n > 0);
  // Leave Chrome running until the desktop has durably stored the request.
  const result = await send({ url, pageUrl: item.referrer, referer: item.referrer, filename, size, kind: 'download' });
  if (!result.ok) return;
  try {
    const [latest] = await chrome.downloads.search({ id: item.id });
    if (latest?.state === 'in_progress' && !latest.paused) await chrome.downloads.cancel(item.id);
  } catch { /* keep the browser copy and history intact */ }
}
