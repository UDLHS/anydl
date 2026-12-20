// Run with node --test tests/handoff.cjs. Never connects to the network.
const { test } = require('node:test');
const assert = require('node:assert/strict');
const vm = require('node:vm');
const fs = require('node:fs');
const { webcrypto: crypto } = require('node:crypto');
const source = fs.readFileSync(require.resolve('../extension/background.js'), 'utf8');

async function simulate(mode) {
  const events = [];
  let time = Date.now();
  class Clock extends Date {static now(){return time}}
  const listener = { addListener() {} };
  let handle, observe, cookieReads = 0, reads = 0;
  const chrome = {
    webRequest: { onHeadersReceived: listener, onBeforeRequest:{addListener(fn){observe=fn}} },
    tabs: { onRemoved: listener, onUpdated: listener },
    runtime: { id:'anydl', getManifest:()=>({version:'0.1.4'}), onStartup:listener,onMessage: listener, onInstalled: listener },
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
      async pause(){events.push('pause')}, async resume(){events.push('resume')},
      async download(){events.push('restart')},
      async search() { return [{ state: ++reads === 1 && mode === 'finished' ? 'complete' : 'in_progress' }]; },
      async cancel(id) { assert.equal(id, 7); events.push('cancel'); }
    }
  };
  const key = await crypto.subtle.importKey('raw', Buffer.alloc(32, 171), 'AES-GCM', false, ['decrypt','encrypt']);
  let token, polls = 0;
  async function fetch(url, {body}) {
    const route = new URL(url).pathname.slice(1);
    const iv = body.slice(0,12);
    const plain = await crypto.subtle.decrypt({name:'AES-GCM',iv,additionalData:Buffer.from(route)}, key, body.slice(12));
    events.push(route);
    let state='';
    if (route === 'add') {
      const request = JSON.parse(Buffer.from(plain));
      assert.equal(request.kind,'download');
      token = Number(Buffer.from(iv).readBigUInt64BE() >> 12n);
      assert.ok(token && Number.isSafeInteger(token));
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
    if (route==='watch') {
      assert.equal(JSON.parse(Buffer.from(plain)).token,token);
      polls++;
      if(mode==='long-review' && polls===1) time += 15000;
      state=mode==='long-review' ? (polls===1?'confirming':polls===2?'waiting':'failed') : mode==='review' && polls===1?'confirming':mode==='later'?'paused': mode==='failed'?'failed':mode==='cancelled'?'cancelled':
        mode==='slow' && polls===1?'waiting':mode==='late'? (polls===1?'receiving':'failed'):'done';
    }
    const nonce = crypto.getRandomValues(new Uint8Array(12));
    const bytes = await crypto.subtle.encrypt({name:'AES-GCM',iv:nonce,additionalData:Buffer.from('receipt')},key,Buffer.concat([iv,Buffer.from(state)]));
    const receipt = [...nonce,...new Uint8Array(bytes)];
    if (mode === 'tampered' && route === 'add') receipt[20] ^= 1;
    return {ok:true,headers:new Headers(),json:async()=>receipt};
  }
  vm.runInNewContext(source,{chrome,Date:Clock,navigator:{userAgent:'TestBrowser/1'},crypto,fetch,TextEncoder,TextDecoder,AbortSignal,setTimeout(fn,ms){if(ms!==3000)queueMicrotask(fn)}});
  if(mode==='form') observe({url:'https://example.org/archive.zip',method:'POST'});
  // Chrome holds its Save As window until suggest() is called.
  await new Promise(done => assert.equal(handle({id:7,byExtensionId:mode==='self'?'anydl':undefined,state:'in_progress',url:'https://example.org/archive.zip',filename:'archive.zip',totalBytes:42,fileSize:-1}, () => { events.push('chrome continues'); done(); }), true));
  // Let an asynchronous return receipt or late recovery finish.
  for(let n=0;n<4;n++) await new Promise(resolve=>setTimeout(resolve,5));
  assert.equal(events.filter(x=>x==='chrome continues').length,1);
  assert.equal(cookieReads,['opted-out','unpaired','form','self'].includes(mode)?0:1);
  return events.filter(x=>!['chrome continues','version'].includes(x));
}

for (const mode of ['rejected','timeout','wrong','tampered']) {
  test('Chrome retains download on '+mode, async()=>assert.deepEqual(await simulate(mode), ['add']));
}
for (const mode of ['finished','failed']) {
  test('original survives '+mode,async()=>assert.deepEqual(await simulate(mode),['add','pause','watch','resume']));
}
for (const mode of ['unpaired','form','self']) {
  test('no network or cookies for '+mode,async()=>assert.deepEqual(await simulate(mode),[]));
}
for (const mode of ['ok','opted-out','cancelled','later']) {
  test('authenticated handoff '+mode,async()=>assert.deepEqual(await simulate(mode),['add','pause','watch','cancel']));
}
test('wait for bytes before cancelling',async()=>assert.deepEqual(await simulate('slow'),['add','pause','watch','watch','cancel']));
test('explicit late failure returns GET to Chrome once',async()=>assert.deepEqual(await simulate('late'),['add','pause','watch','cancel','watch','restart']));
test('confirmation remains pending until user chooses',async()=>assert.deepEqual(await simulate('review'),['add','pause','watch','watch','cancel']));
test('a long review releases Chrome only after receipt and can still recover a later failure',async()=>{
  assert.deepEqual(await simulate('long-review'),['add','pause','watch','cancel','watch','watch','restart']);
});
