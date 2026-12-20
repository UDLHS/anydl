// Run with node --test tests/handoff.cjs. Never connects to the network.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const fs = require('node:fs');
const { webcrypto: crypto } = require('node:crypto');
const source = fs.readFileSync(require.resolve('../extension/background.js'), 'utf8');

async function simulate(mode) {
  const events = [];
  const listener = { addListener() {} };
  let handle, cookieReads = 0, reads = 0;
  const chrome = {
    webRequest: { onHeadersReceived: listener },
    tabs: { onRemoved: listener, onUpdated: listener },
    runtime: { onMessage: listener, onInstalled: listener },
    contextMenus: { onClicked: listener },
    action: { setBadgeText() {}, setBadgeBackgroundColor() {} },
    cookies: { async getAll() {
      cookieReads++;
      return [{domain:'example.org',name:'login',value:'demo-session',path:'/',secure:true,hostOnly:true}];
    } },
    storage: { local: {
      async setAccessLevel() {},
      async get(query) {
        if (query === 'pairing') return mode === 'unpaired' ? {} : { pairing: 'ab'.repeat(32) };
        if (query === 'shareCookies') return mode==='opted-out' ? {shareCookies:false} : {};
        return {};
      }
    }},
    downloads: {
      onDeterminingFilename: { addListener(fn) { handle = fn; } },
      async search() { return [{ state: ++reads === 1 && mode === 'finished' ? 'complete' : 'in_progress' }]; },
      async cancel(id) { assert.equal(id, 7); events.push('cancel'); }
    }
  };
  const key = await crypto.subtle.importKey('raw', Buffer.alloc(32, 171), 'AES-GCM', false, ['decrypt','encrypt']);
  async function fetch(url, {body}) {
    const route = new URL(url).pathname.slice(1);
    const iv = body.slice(0,12);
    const plain = await crypto.subtle.decrypt({name:'AES-GCM',iv,additionalData:Buffer.from(route)}, key, body.slice(12));
    events.push(route);
    if (route === 'add') {
      const request = JSON.parse(Buffer.from(plain));
      assert.equal(request.url, 'https://example.org/archive.zip');
      assert.equal(request.userAgent, 'TestBrowser/1');
      assert.deepEqual([request.filename, request.size], ['archive.zip', 42]);
      assert.equal(Buffer.from(body).includes('demo-session'),false);
      if (mode!=='opted-out') {
        assert.equal(request.cookies.length,1);
        assert.equal(request.cookies[0].value,'demo-session');
        assert.equal(request.cookies[0].secure,true);
      } else assert.deepEqual(request.cookies, []);
      if (mode === 'timeout') throw new Error('timeout');
      if (mode === 'rejected') return {ok:false};
      if (mode === 'wrong') iv[0] ^= 1;
    }
    const nonce = crypto.getRandomValues(new Uint8Array(12));
    const bytes = await crypto.subtle.encrypt({name:'AES-GCM',iv:nonce,additionalData:Buffer.from('receipt')},key,iv);
    const receipt = [...nonce,...new Uint8Array(bytes)];
    if (mode === 'tampered' && route === 'add') receipt[20] ^= 1;
    return {ok:true,headers:new Headers(),json:async()=>receipt};
  }
  vm.runInNewContext(source,{chrome,navigator:{userAgent:'TestBrowser/1'},crypto,fetch,TextEncoder,AbortSignal,setTimeout(){}});
  // Chrome holds its Save As window until suggest() is called.
  await new Promise(done => assert.equal(handle({id:7,state:'in_progress',url:'https://example.org/archive.zip',filename:'archive.zip',totalBytes:42,fileSize:-1}, () => { events.push('chrome continues'); done(); }), true));
  assert.equal(events.pop(), 'chrome continues');
  assert.equal(cookieReads,['opted-out','unpaired'].includes(mode)?0:1);
  return events;
}

for (const mode of ['rejected','timeout','wrong','tampered','finished']) {
  test('Chrome retains download on '+mode, async()=>assert.deepEqual(await simulate(mode), ['ping','add']));
}
test('no network before pairing',async()=>assert.deepEqual(await simulate('unpaired'),[]));
test('cancel only after authenticated receipt',async()=>assert.deepEqual(await simulate('ok'),['ping','add','cancel']));
test('logins can be turned off',async()=>assert.deepEqual(await simulate('opted-out'),['ping','add','cancel']));
