// Build the release CLI first, then run node --test tests/recovery.cjs.
// All transfers are local. Only the children started by this test are terminated.
//
// A real anydl process is killed (no chance to save) at several points of a
// download; a second run must finish with the exact bytes, fetching only what
// the last checkpoint did not cover, and the work lost by the kill must stay
// within about two seconds of transfer (flush every 1 s + checkpoint every 1 s).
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

// ANYDL_CLI picks another build (e.g. an older release, for comparison).
const cli = process.env.ANYDL_CLI || path.resolve(__dirname,'../engine/target/release',process.platform==='win32'?'anydl.exe':'anydl');
const digest = data => createHash('sha256').update(data).digest('hex');
const SIZE = 12*1024*1024, STEP = 32768, PAUSE = 55; // about 0.6 MB/s per connection

for (const at of [0.1, 0.4, 0.75]) {
  test(`hard kill at ${at*100}% resumes exactly and loses little`, {timeout:90000}, async t=>{
    const dir=fs.mkdtempSync(path.join(os.tmpdir(),'anydl-recovery-'));
    const src=randomBytes(SIZE);
    let recovering=false, requested=0, served=0;
    const server=http.createServer(async(req,res)=>{
      const range=/^bytes=(\d+)-(\d+)$/.exec(req.headers.range || '');
      if(!range){res.writeHead(400);res.end();return}
      const start=+range[1], end=+range[2], size=end-start+1;
      if(recovering && size>1) requested+=size;
      res.writeHead(206,{'Content-Type':'application/zip','ETag':'"stable"',
        'Content-Length':size,'Content-Range':'bytes '+start+'-'+end+'/'+src.length});
      if(recovering || size===1){res.end(src.subarray(start,end+1));return}
      for(let pos=start;pos<=end && !res.destroyed;pos+=STEP){
        const chunk=src.subarray(pos,Math.min(end+1,pos+STEP));
        res.write(chunk);
        served+=chunk.length;
        await delay(PAUSE);
      }
      res.end();
    });
    let child;
    t.after(()=>{
      if(child && child.exitCode===null && child.signalCode===null)child.kill();
      server.closeAllConnections();
      server.close();
      fs.rmSync(dir,{recursive:true,force:true});
    });
    server.listen(0,'127.0.0.1');
    await once(server,'listening');
    const url='http://127.0.0.1:'+server.address().port+'/test.zip';
    const run=()=>spawn(cli,['--fixed','-n','2','--single-ip','-o',dir,url],{windowsHide:true,stdio:'ignore'});
    const file=path.join(dir,'test.zip');
    child=run();
    const exited=once(child,'exit');
    const t0=Date.now();
    while(served<at*SIZE && child.exitCode===null && Date.now()-t0<60000) await delay(20);
    const killedAfter=(Date.now()-t0)/1000, servedAtKill=served;
    child.kill();
    await exited;
    assert.equal(fs.existsSync(file),false,'nothing published from an interrupted run');
    const meta=JSON.parse(fs.readFileSync(file+'.anydl','utf8'));
    const checkpointed=meta.segs.reduce((sum,s)=>sum+s.pos-s.start,0);
    const lost=servedAtKill-checkpointed;
    const rate=servedAtKill/killedAfter;
    recovering=true;
    child=run();
    const [code]=await once(child,'exit');
    assert.equal(code,0);
    assert.equal(digest(fs.readFileSync(file)),digest(src));
    assert.equal(requested,src.length-checkpointed,'re-fetched exactly what the checkpoint did not cover');
    assert.equal(fs.existsSync(file+'.anydl'),false);
    assert.equal(fs.existsSync(file+'.anydl-part'),false);
    t.diagnostic(`killed after ${killedAfter.toFixed(1)} s at ${(servedAtKill/1048576).toFixed(2)} MiB; checkpointed ${(checkpointed/1048576).toFixed(2)} MiB; lost ${(lost/1048576).toFixed(2)} MiB = ${(lost/rate).toFixed(2)} s of transfer`);
    assert.ok(lost <= rate*2.5 + 2*STEP, `lost ${lost} bytes (${(lost/rate).toFixed(2)} s of transfer)`);
  });
}
