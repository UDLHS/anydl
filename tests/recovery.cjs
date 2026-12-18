// Build the release CLI first, then run node --test tests/recovery.cjs.
// All transfers are local. Only the child started by this test is terminated.
const {test} = require('node:test');
const assert = require('node:assert/strict');
const {spawn} = require('node:child_process');
const {createHash,randomBytes} = require('node:crypto');
const {once} = require('node:events');
const http = require('node:http');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const {setTimeout:delay} = require('node:timers/promises');

const cli = path.resolve(__dirname,'../engine/target/release',process.platform==='win32'?'anydl.exe':'anydl');
const digest = data => createHash('sha256').update(data).digest('hex');

test('recover a real interrupted process without missing or re-fetching checkpointed bytes', {timeout:60000}, async t=>{
  const dir=fs.mkdtempSync(path.join(os.tmpdir(),'anydl-recovery-'));
  const src=randomBytes(12*1024*1024);
  let recovering=false, requested=0;
  const server=http.createServer(async(req,res)=>{
    const range=/^bytes=(\d+)-(\d+)$/.exec(req.headers.range || '');
    if(!range){res.writeHead(400);res.end();return}
    const start=+range[1], end=+range[2], size=end-start+1;
    if(recovering && size>1) requested+=size;
    res.writeHead(206,{'Content-Type':'application/zip','ETag':'"stable"',
      'Content-Length':size,'Content-Range':'bytes '+start+'-'+end+'/'+src.length});
    if(recovering || size===1){res.end(src.subarray(start,end+1));return}
    for(let pos=start;pos<=end && !res.destroyed;pos+=32768){
      res.write(src.subarray(pos,Math.min(end+1,pos+32768)));
      await delay(55);
    }
    res.end();
  });
  let child;
  t.after(()=>{
    if(child && child.exitCode===null && child.signalCode===null)child.kill();
    server.closeAllConnections();
    server.close();
  });
  server.listen(0,'127.0.0.1');
  await once(server,'listening');
  const url='http://127.0.0.1:'+server.address().port+'/test.zip';
  const run=()=>spawn(cli,['--fixed','-n','2','-o',dir,url],{windowsHide:true,stdio:'ignore'});
  const file=path.join(dir,'test.zip');
  child=run();
  const exited=once(child,'exit');
  let done=0;
  const until=Date.now()+30000;
  while(Date.now()<until && child.exitCode===null){
    await delay(100);
    if(!fs.existsSync(file+'.anydl'))continue;
    const snapshot=JSON.parse(fs.readFileSync(file+'.anydl','utf8'));
    done=snapshot.segs.reduce((sum,s)=>sum+s.pos-s.start,0);
    if(done>0)break;
  }
  assert.ok(done>0 && done<src.length,'expected a partial checkpoint');
  child.kill();
  await exited;
  assert.equal(fs.existsSync(file),false);
  recovering=true;
  child=run();
  const [code]=await once(child,'exit');
  assert.equal(code,0);
  assert.equal(digest(fs.readFileSync(file)),digest(src));
  assert.equal(requested,src.length-done);
  assert.equal(fs.existsSync(file+'.anydl'),false);
  assert.equal(fs.existsSync(file+'.anydl-part'),false);
  fs.unlinkSync(file);
  fs.rmdirSync(dir);
});
