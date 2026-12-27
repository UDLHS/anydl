// Which media the extension hands over for a video in a player's frame.
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const { webcrypto: crypto } = require('node:crypto');
const source = fs.readFileSync(require.resolve('../extension/background.js'),'utf8');

/** The worker, with what an earlier one saved in the session store. */
function worker(session = {}) {
  const heard = [], none = {addListener(){}};
  let message; const sent = [];
  const chrome = {
    webRequest:{onHeadersReceived:{addListener(fn,filter){heard.push([fn,filter.types])}},onBeforeRequest:none},
    tabs:{onRemoved:none},
    runtime:{id:'anydl',getManifest:()=>({version:'1'}),onStartup:none,onInstalled:none,onMessage:{addListener(fn){message=fn}}},
    contextMenus:{onClicked:none},action:{setBadgeText(){},setBadgeBackgroundColor(){}},
    cookies:{async getAll(){return []}},
    downloads:{onDeterminingFilename:none},
    storage:{local:{async setAccessLevel(){},async get(q){return q==='pairing'?{pairing:'ab'.repeat(32)}:{}}},
      session:{async get(){return structuredClone(session)},async set(v){Object.assign(session,structuredClone(v))}}},
  };
  vm.runInNewContext(source,{chrome,crypto,URL,TextEncoder,TextDecoder,Uint8Array,AbortSignal,navigator:{userAgent:'Test'},console,
    setTimeout:(fn,ms)=>setTimeout(fn,ms>1000?0:1),clearTimeout,
    async fetch(url,{body}){
      const key = await crypto.subtle.importKey('raw',Buffer.from('ab'.repeat(32),'hex'),'AES-GCM',false,['decrypt']);
      const route = url.split('/').pop();
      sent.push(JSON.parse(Buffer.from(await crypto.subtle.decrypt({name:'AES-GCM',iv:body.slice(0,12),additionalData:Buffer.from(route)},key,body.slice(12)))));
      throw Error('no app here');
    }});
  const rest = () => new Promise(r=>setTimeout(r,15));
  return {
    session, rest,
    async load(type,frameId,url,ct='',more={}){
      for (const [fn,types] of heard) if (types.includes(type)) await fn({type,tabId:5,frameId,url,statusCode:200,responseHeaders:[{name:'Content-Type',value:ct}],...more});
      await rest();
    },
    async press(frameId){
      await new Promise(r=>message({type:'video',pageUrl:'https://player.example/1',title:'File 1 - Player'},{tab:{id:5,title:'Watch Show 14'},frameId},r));
      return sent.at(-1);
    },
  };
}
const HLS = 'application/vnd.apple.mpegurl';

test('a player frame sends its own streams first and the name of the page around it', async()=>{
  const w = worker();
  await w.load('main_frame',0,'https://show.example/14','text/html');
  await w.load('sub_frame',3,'https://player.example/1','text/html');
  await w.load('xmlhttprequest',3,'https://cdn.example/segment/master.m3u8',HLS);
  await w.load('xmlhttprequest',3,'https://cdn.example/a/seg-1.ts','video/mp2t');
  await w.load('media',9,'https://ads.example/ad.mp4','video/mp4');
  const got = await w.press(3);
  assert.deepEqual(got.sniffed,['https://cdn.example/segment/master.m3u8','https://ads.example/ad.mp4']);
  assert.equal(got.title,'Watch Show 14');
  assert.equal(got.pageUrl,'https://player.example/1');
  assert.equal((await w.press(0)).title,'File 1 - Player');
});

test('the next episode in the frame forgets the last one; a download does not', async()=>{
  const w = worker();
  await w.load('xmlhttprequest',3,'https://cdn.example/13.m3u8',HLS);
  await w.load('sub_frame',3,'https://player.example/2','text/html');
  await w.load('xmlhttprequest',3,'https://cdn.example/14.m3u8',HLS);
  await w.load('main_frame',0,'https://show.example/a.zip','application/zip');
  assert.deepEqual((await w.press(3)).sniffed,['https://cdn.example/14.m3u8']);
  await w.load('main_frame',0,'https://show.example/','text/html');
  assert.deepEqual((await w.press(3)).sniffed,[]);
});

test('streams are still known after Chrome stopped the worker', async()=>{
  const first = worker();
  await first.load('xmlhttprequest',3,'https://cdn.example/14.m3u8',HLS);
  const second = worker(first.session);
  assert.deepEqual((await second.press(3)).sniffed,['https://cdn.example/14.m3u8']);
});
