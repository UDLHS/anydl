'use strict';
// anydl: puts a "Download" button on the top-right corner of videos.
(() => {
  if (window.__anydl) return;
  window.__anydl = true;
  // Stay out of "checking your browser" pages (Cloudflare and others):
  // anything we add there can make the check fail.
  const isCheckPage = () => !!document.querySelector('script[src*="/cdn-cgi/challenge-platform/"], #challenge-form, #cf-challenge-running')
    || /^(just a moment|attention required|checking your browser)/i.test(document.title);
  if (isCheckPage()) return;

  let enabled = true, takeOver = true;
  chrome.runtime.sendMessage({ type: 'settings' }, s => { if (s) { enabled = s.showButton; takeOver = s.takeOver; } });
  chrome.storage.onChanged.addListener(ch => {
    if (ch.showButton) { enabled = ch.showButton.newValue; if (!enabled) hide(); }
    if (ch.takeOver) takeOver = ch.takeOver.newValue;
  });

  // Magnet links go to anydl (when it's running), like browser downloads do.
  document.addEventListener('click', e => {
    // A page can fake clicks. Only a person's counts, or a script reacting to one.
    if (!e.isTrusted && !navigator.userActivation?.isActive) return;
    if (!takeOver || e.button !== 0 || e.ctrlKey || e.shiftKey || e.altKey || e.metaKey) return;
    const a = e.target.closest && e.target.closest('a[href^="magnet:" i]');
    if (!a) return;
    e.preventDefault();
    e.stopPropagation();
    chrome.runtime.sendMessage({ type: 'magnet', url: a.href, pageUrl: location.href, title: document.title }, res => {
      // anydl isn't running: hand it to whatever normally opens magnet links.
      if (!res || !res.taken) location.href = a.href;
    });
  }, true);

  // One button for the page, inside a shadow root so site CSS can't touch it.
  const host = document.createElement('anydl-button');
  host.style.cssText = 'all:initial;position:fixed;z-index:2147483647;top:0;left:0;display:none;';
  const root = host.attachShadow({ mode: 'closed' });
  root.innerHTML = `<style>
    .b{display:flex;align-items:center;gap:7px;height:30px;padding:0 12px 0 8px;border-radius:15px;border:1px solid rgba(255,255,255,.35);
       background:linear-gradient(#2b8af0,#1466c8);color:#fff;font:600 13px/1 "Segoe UI",system-ui,sans-serif;cursor:pointer;
       box-shadow:0 4px 14px rgba(0,0,0,.35);white-space:nowrap;transition:transform .12s, opacity .2s;user-select:none}
    .b:hover{transform:translateY(-1px);background:linear-gradient(#3b95f5,#1a70d6)}
    .b:active{transform:translateY(1px)}
    .b svg{width:18px;height:18px;flex:none}
    .b.ok{background:linear-gradient(#36ad5c,#238a45)}
    .b.bad{background:linear-gradient(#e05a5a,#c13d3d)}
    .row{display:flex;gap:6px;justify-content:flex-end}
    .b.alt{padding:0 12px;background:linear-gradient(#4a5563,#353d48)}
    .b.alt:hover{background:linear-gradient(#566273,#3e4753)}
    .choices{position:absolute;right:0;width:218px;box-sizing:border-box;padding:5px;border-radius:10px;background:#19212e;color:white;box-shadow:0 5px 18px #0006;overflow:auto}
    .choices button{display:flex;justify-content:space-between;align-items:center;padding:8px 10px;width:100%;background:none;border:0;color:inherit;font:600 13px "Segoe UI",sans-serif;cursor:pointer;border-radius:5px}
    .choices button:hover,.choices button:focus-visible{background:#1764b7}
    .choices small,.choices button:last-child{color:#c1dcfc;font-weight:400}
    .choices button:last-child{border-top:1px solid #ffffff30}
    .tip{position:absolute;top:36px;right:0;max-width:260px;background:#1d2127;color:#fff;font:12px/1.4 "Segoe UI",system-ui,sans-serif;padding:7px 10px;border-radius:6px;box-shadow:0 4px 14px rgba(0,0,0,.4);display:none}
  </style>
  <div class="row"><div class="b alt" title="Pick videos from the whole playlist">Whole playlist</div>
  <div class="b main" role="button" tabindex="0" part="button"><svg viewBox="0 0 24 24"><rect width="24" height="24" rx="6" fill="rgba(255,255,255,.18)"/><path d="M12 5v9m-4-4 4 4 4-4M7 18h10" stroke="#fff" stroke-width="2.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/></svg><span>Download this video</span></div></div>
  <div class="choices" hidden></div><div class="tip"></div>`;
  const btn = root.querySelector('.main'), alt = root.querySelector('.alt'), label = root.querySelector('span'), tip = root.querySelector('.tip');
  // Added to the page only when a video first needs the button.
  const attach = () => { if (!host.isConnected) (document.fullscreenElement || document.body || document.documentElement).appendChild(host); };

  let current = null, hideTimer = 0;

  function hide() { closeMenu(); host.style.display = 'none'; current = null; }

  function place() {
    if (!current) return;
    attach();
    const r = current.getBoundingClientRect();
    if (r.width < 160 || r.height < 90 || r.bottom < 0 || r.top > innerHeight || !current.isConnected) { hide(); return; }
    host.style.display = 'block';
    const w = host.offsetWidth || 170;
    host.style.left = Math.max(4, Math.min(innerWidth - w - 4, r.right - w - 10)) + 'px';
    host.style.top = Math.max(4, r.top + 10) + 'px';
  }

  function showFor(video) {
    if (!enabled) return;
    clearTimeout(hideTimer);
    if (current !== video) {
      current = video;
      const r = video.getBoundingClientRect();
      target = null;
      setTarget(targetFor(video, r.left + r.width / 2, r.top + r.height / 2));
    }
    place();
    hideTimer = setTimeout(() => { if (!hovering) hide(); }, 3500);
  }

  // What the button downloads: {kind:'video'|'playlist', url, list?}.
  let target = null, busy = false;
  function reset() {
    busy = false;
    btn.className = 'b main'; tip.style.display = 'none';
    label.textContent = target && target.kind === 'playlist' ? 'Download playlist' : videoId(target) ? 'Download this video ▾' : 'Download this video';
    alt.style.display = target && target.list ? 'flex' : 'none';
  }
  function setTarget(t) {
    const same = t && target && t.kind === target.kind && t.url === target.url && t.list === target.list;
    target = t;
    if (!same) closeMenu();
    if (!same && !busy) { reset(); place(); }
  }

  // YouTube: playlist cards link to watch?v=…&list=… (no index); a video
  // inside a playlist has &index=. Hover previews play in one shared player
  // laid over the card, so read the links under the pointer, not the video's.
  const YT = /(^|\.)youtube\.com$/.test(location.hostname);
  // A Mix (RD…) has no page of its own: it opens only together with a video.
  const playlistUrl = (id, v) => 'https://www.youtube.com/' + (v && /^RD(?!CLAK)/.test(id) ? 'watch?v=' + encodeURIComponent(v) + '&' : 'playlist?') + 'list=' + encodeURIComponent(id);
  const videoOnly = href => { const u = new URL(href); for (const k of ['list', 'index', 'pp', 'start_radio']) u.searchParams.delete(k); return u.href; };
  // The preview player lies on top of the card with its own plain video
  // link, so look at every link under the pointer: if any is a playlist
  // (the card's), the card is a playlist.
  function ytLinkAt(x, y) {
    const seen = new Set();
    let video = null;
    for (const el of document.elementsFromPoint(x, y)) {
      const a = el.closest && el.closest('a[href]');
      if (!a || seen.has(a)) continue;
      seen.add(a);
      let u; try { u = new URL(a.href); } catch { continue; }
      if (!/(^|\.)youtube\.com$/.test(u.hostname)) continue;
      const list = u.searchParams.get('list');
      if (u.pathname === '/playlist' && list) return { kind: 'playlist', url: playlistUrl(list) };
      if (u.pathname === '/watch' || u.pathname.startsWith('/shorts/')) {
        // A video inside a playlist (&index=) is just that video.
        if (u.searchParams.has('index')) return { kind: 'video', url: videoOnly(u.href) };
        if (list) return { kind: 'playlist', url: playlistUrl(list, u.searchParams.get('v')) };
        video = video || { kind: 'video', url: videoOnly(u.href) };
      }
    }
    return video;
  }
  function targetFor(v, x, y) {
    if (YT) {
      if (location.pathname === '/watch' && v.closest('#movie_player')) {
        const here = new URL(location.href).searchParams, list = here.get('list');
        return { kind: 'video', url: videoOnly(location.href), list: list ? playlistUrl(list, here.get('v')) : null };
      }
      const t = ytLinkAt(x, y);
      if (t) return t;
    }
    return { kind: 'video', url: (isFeed() && postLink(v)) || location.href };
  }

  // The button stays while the pointer is over the video (or the button),
  // and goes 1.5 s after it leaves. Playing a video also shows it briefly.
  let hovering = false;
  const isVideo = el => el && el.tagName === 'VIDEO';
  const inside = (r, x, y) => x >= r.left && x <= r.right && y >= r.top && y <= r.bottom;
  let pending = false;
  document.addEventListener('mousemove', e => {
    if (pending) return;
    pending = true;
    requestAnimationFrame(() => {
      pending = false;
      const { clientX: x, clientY: y } = e;
      if (host.style.display === 'block' && (e.target===host || inside(host.getBoundingClientRect(), x, y) || (!menu.hidden && inside(menu.getBoundingClientRect(),x,y)))) { hovering = true; clearTimeout(hideTimer); return; }
      hovering = false;
      if (current && inside(current.getBoundingClientRect(), x, y)) { clearTimeout(hideTimer); setTarget(targetFor(current, x, y)); place(); return; }
      // Players cover the video with their own controls: find the video under the pointer.
      const v = document.elementsFromPoint(x, y).find(isVideo);
      if (v) { if (enabled) { clearTimeout(hideTimer); if (current !== v) { current = v; target = null; } setTarget(targetFor(v, x, y)); place(); } }
      else if (current) { clearTimeout(hideTimer); hideTimer = setTimeout(() => { if (!hovering) hide(); }, 1500); }
    });
  }, { passive: true, capture: true });
  document.addEventListener('play', e => { if (isVideo(e.target)) showFor(e.target); }, true);
  addEventListener('scroll', place, { passive: true, capture: true });
  addEventListener('resize', place, { passive: true });
  document.addEventListener('fullscreenchange', () => {
    if (!host.isConnected) return;
    (document.fullscreenElement || document.body || document.documentElement).appendChild(host);
    place();
  });

  // Feeds (Instagram, X, Facebook, Reddit): the page URL is the feed, so use the post's own link.
  const POST_RE = /\/(p|reel|reels|tv|status|statuses|videos?|watch|shorts|comments|post|clip)\/|[?&]v=|story_fbid|\/permalink\//i;
  function postLink(video) {
    for (let el = video, i = 0; el && i < 25; el = el.parentElement, i++) {
      const links = el.querySelectorAll ? el.querySelectorAll('a[href]') : [];
      for (const a of links) {
        if (POST_RE.test(a.href) && a.href !== location.href && !/\/(likes?|comments?\/?$|share)/.test(a.pathname)) return a.href;
      }
      if (el.tagName === 'ARTICLE') break;
    }
    return null;
  }
  const isFeed = () => !POST_RE.test(location.pathname + location.search);

  const menu = root.querySelector('.choices');
  function videoId(t) {
    if (!YT || t?.kind !== 'video') return null;
    const u = new URL(t.url);
    const id = u.pathname === '/watch' ? u.searchParams.get('v') : u.pathname.match(/^\/(?:shorts|embed)\/([^/]+)/)?.[1];
    return /^[\w-]{11}$/.test(id || '') ? id : null;
  }
  function closeMenu() {
    menu.hidden = true;
    btn.setAttribute('aria-expanded','false');
  }
  function playerInfo(id) {
    // The page can change this attribute. Only accept scalar display values
    // for the video already targeted by the isolated content script.
    let data;
    const key = 'data-anydl-info';
    current.removeAttribute(key);
    current.dispatchEvent(new Event('anydl-video-info',{bubbles:true,composed:true}));
    const raw = current.getAttribute(key);
    current.removeAttribute(key);
    if (!raw || raw.length > 8192) return null;
    try { data = JSON.parse(raw); } catch { return null; }
    if (data?.id !== id || !Array.isArray(data.qualities)) return null;
    const bytes = n => Number.isSafeInteger(n) && n>0 ? n : null;
    const qualities = [];
    for (const q of data.qualities) {
      const h = q?.height;
      if (Number.isInteger(h) && h>=72 && h<=8640 && !qualities.some(x=>x.height===h))
        qualities.push({height:h,size:bytes(q.size)});
    }
    qualities.sort((a,b)=>b.height-a.height);
    return {title: typeof data.title==='string' ? data.title.slice(0,180) : '',
      video:{id,qualities:qualities.slice(0,16),audio_size:bytes(data.audio_size)}};
  }
  function openMenu(id) {
    const info = playerInfo(id);
    const url = 'https://www.youtube.com/watch?v=' + id;
    const page = location.href;
    menu.replaceChildren();
    const option = (text, selected, bytes) => {
      const item = document.createElement('button');
      item.textContent = text;
      if (bytes) {
        const size = document.createElement('small');
        size.textContent = '≈ ' + (bytes/1048576).toFixed(1) + ' MB';
        item.append(size);
      }
      item.onclick = event => {
        if (!event.isTrusted || busy) return;
        closeMenu();
        if (!current?.isConnected || videoId(target)!==id || location.href!==page) return;
        if (!selected) return sendTo(url,null);
        const fresh = playerInfo(id);
        if (!fresh) { hide(); return; }
        sendTo(url,null, {...info.video,selected}, fresh.title || info.title || id);
      };
      menu.append(item);
    };
    if (info) {
      for (const q of info.video.qualities) option(q.height+'p','v'+q.height,q.size);
      if (!info.video.qualities.length) option('Best available','best');
      option('Audio only · M4A','m4a',info.video.audio_size);
      option('Audio only · MP3','mp3');
    }
    option(info?.video.qualities.length ? 'More options in anydl…' : 'Find qualities in anydl…',null);
    menu.hidden = false;
    btn.setAttribute('aria-expanded','true');
    const rect = host.getBoundingClientRect();
    const above = innerHeight-rect.bottom < 180 && rect.top > innerHeight-rect.bottom;
    menu.style.top = above ? 'auto' : '34px';
    menu.style.bottom = above ? '34px' : 'auto';
    menu.style.maxHeight = Math.min(410,(above ? rect.top : innerHeight-rect.bottom)-10)+'px';
  }
  host.addEventListener('mouseenter',()=>{hovering=true;clearTimeout(hideTimer);});
  document.addEventListener('pointerdown',e=>{if(e.target!==host) closeMenu();},true);
  document.addEventListener('keydown',e=>{if(e.key==='Escape') closeMenu();},true);
  document.addEventListener('yt-navigate-start',hide);
  btn.addEventListener('keydown',e=>{
    if(e.key==='Enter'||e.key===' '){ e.preventDefault(); e.stopPropagation(); btn.click(); }
  });

  function sendTo(pageUrl, src, video, title=document.title) {
    closeMenu();
    busy = true;
    label.textContent = 'Sending to anydl…';
    chrome.runtime.sendMessage({ type: 'video', pageUrl, src, video, title }, res => {
      if (res && res.ok) { btn.className = 'b ok'; label.textContent = 'Sent to anydl'; }
      else {
        btn.className = 'b bad'; label.textContent = 'anydl not running';
        tip.textContent = (res && res.error) || 'Start the anydl app, then try again.'; tip.style.display = 'block';
      }
      setTimeout(reset, 3500);
    });
  }
  btn.addEventListener('click', () => {
    const v = current; if (!v || busy) return;
    const id = videoId(target);
    if (id) return menu.hidden ? openMenu(id) : closeMenu();
    const t = target || { kind: 'video', url: location.href };
    // A direct file the page plays (not YouTube's blob: streams or fragments).
    const src = t.kind === 'video' && !YT && /^https?:/.test(v.currentSrc || '') && !/\.(m4s|ts)(\?|$)/.test(v.currentSrc) ? v.currentSrc : null;
    sendTo(t.url, src);
  });
  alt.addEventListener('click', () => { if (target && target.list) sendTo(target.list, null); });
})();
