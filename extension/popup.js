'use strict';
const keys = ['showButton', 'takeOver'];
chrome.storage.local.get(keys, s => {
  for (const k of keys) {
    const el = document.getElementById(k);
    el.checked = s[k] !== false;
    el.onchange = () => chrome.storage.local.set({ [k]: el.checked });
  }
});
chrome.runtime.sendMessage({ type: 'status' }, r => {
  const ok = r && r.ok;
  document.getElementById('st').className = 'st ' + (ok ? 'on' : 'off');
  document.getElementById('stText').textContent = ok ? 'connected' : 'app not running';
  document.getElementById('hint').style.display = ok ? 'none' : 'block';
});
