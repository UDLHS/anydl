'use strict';
const keys = ['showButton', 'takeOver','shareCookies'];
chrome.storage.local.get(keys, s => {
  for (const k of keys) {
    const el = document.getElementById(k);
    el.checked = s[k] !== false;
    el.onchange = () => chrome.storage.local.set({ [k]: el.checked });
  }
});
function status(){chrome.runtime.sendMessage({ type: 'status' }, r => {
  const ok = r && r.ok;
  document.getElementById('st').className = 'st ' + (ok ? 'on' : 'off');
  document.getElementById('stText').textContent = ok ? 'Connected · '+r.version :
    r?.desktop ? 'Update needed · app '+r.desktop+' / extension '+r.version : 'Disconnected · '+chrome.runtime.getManifest().version;
  document.getElementById('hint').style.display = ok ? 'none' : 'block';
});
}
document.getElementById('connect').onclick=async()=>{
  const input=document.getElementById('code');
  const pairing=input.value.trim().toLowerCase();
  if(!/^[0-9a-f]{64}$/.test(pairing)) {input.value='';input.placeholder='Invalid code';return}
  await chrome.storage.local.setAccessLevel({accessLevel:'TRUSTED_CONTEXTS'});
  await chrome.storage.local.set({pairing});
  input.value='';
  status();
};
status();
