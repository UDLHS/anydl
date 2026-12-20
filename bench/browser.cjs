// Manual end-to-end fixture. No dependencies, accounts, or private URLs.
// Open the printed URL in the paired browser. Use the benchmark link in
// Chrome (clean profile), IDM and anydl, then compare SHA-256 and elapsed
// time from the first server request through the last byte sent.
const http = require('node:http');
const { createHash } = require('node:crypto');
const { setTimeout: wait } = require('node:timers/promises');
const data = Buffer.alloc(16*1024*1024);
for (let n=0;n<data.length;n+=4) data.writeUInt32LE(n,n);
const hash = b => createHash('sha256').update(b).digest('hex');
function pdf(){
  const stream='BT /F1 24 Tf 36 660 Td (anydl - signed-in PDF test) Tj ET\n';
  const parts=['<< /Type /Catalog /Pages 2 0 R >>','<< /Type /Pages /Kids [3 0 R] /Count 1 >>',
    '<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>',
    '<< /Length '+stream.length+' >>\nstream\n'+stream+'endstream','<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>'];
  let body='%PDF-1.4\n',xref='xref\n0 6\n0000000000 65535 f \n';
  parts.forEach((s,i)=>{xref+=String(body.length).padStart(10,'0')+' 00000 n \n';body+=(i+1)+' 0 obj\n'+s+'\nendobj\n'});
  return Buffer.from(body+xref+'trailer\n<< /Size 6 /Root 1 0 R >>\nstartxref\n'+body.length+'\n%%EOF\n');
}
const doc=pdf();
const port=Number(process.argv[2]||47819);
const server=http.createServer(async(req,res)=>{
  const file=req.url.slice(1);
  if(!file) {
    res.writeHead(200,{'Content-Type':'text/html','Set-Cookie':'anydl_demo=allowed; Path=/; HttpOnly; SameSite=Lax'});
    return res.end('<title>anydl checks</title><h1>anydl checks</h1>'+['anydl-speed.bin','anydl-single.bin','anydl-viewer.pdf','anydl-stream.csv','anydl-fallback.csv','anydl-controls.bin'].map(f=>'<p><a href="/'+f+'">'+f+'</a></p>').join('')+'<form method="POST" action="anydl-post.csv"><button>POST file</button></form>');
  }
  if(!/^anydl-((speed|single|controls)\.bin|viewer\.pdf|(stream|fallback|post)\.csv)$/.test(file)){res.writeHead(404);return res.end()}
  const start=performance.now();
  const log=(...args)=>console.log(Date.now(),file,req.method,req.headers.range||'-',...args);
  const browser=req.headers['user-agent']?.includes('Chrome/');
  const login=browser && req.headers.cookie?.includes('anydl_demo=allowed');
  if(!['anydl-speed.bin','anydl-single.bin'].includes(file) && (!login || file.includes('fallback') && req.headers.range || file.includes('post') && req.method!=='POST')){
    log(403);res.writeHead(403);return res.end();
  }
  const isPdf=file.endsWith('.pdf'),csv=file.endsWith('.csv');
  const buf=isPdf?doc:csv?data.subarray(0,4*1024*1024):data;
  const h={'Content-Type':isPdf?'application/pdf':csv?'text/csv':'application/octet-stream','Cache-Control':'no-store',
    'Content-Disposition':(isPdf?'inline':'attachment')+'; filename="'+file+'"'};
  const ranges=!csv && !file.includes('single');
  const range=ranges && /^bytes=(\d+)-(\d*)$/.exec(req.headers.range||'');
  const a=range?+range[1]:0,b=range&&range[2]?Math.min(+range[2],buf.length-1):buf.length-1;
  if(ranges){
    h['Accept-Ranges']='bytes';h.ETag='"test-v1"';h['Content-Length']=b-a+1;
    if(range)h['Content-Range']='bytes '+a+'-'+b+'/'+buf.length;
  }
  log('start',range?206:200);
  res.writeHead(range?206:200,h);
  const step=65536;
  for(let p=a;p<=b;p+=step){
    if(res.destroyed){log('disconnected');return}
    if(!res.write(buf.subarray(p,Math.min(p+step,b+1))) && !res.destroyed) {
      await new Promise(resolve=>{
        function ready(){res.off('drain',ready);res.off('close',ready);resolve()}
        res.once('drain',ready);res.once('close',ready);
      });
    }
    if(p+step<=b)await wait(file.includes('controls')?300:csv?170:10);
  }
  res.end(()=>log('sent',b-a+1,Math.round(performance.now()-start)+'ms'));
});
server.listen(port,'127.0.0.1',()=>console.log('http://127.0.0.1:'+port+'/',hash(data),hash(doc),hash(data.subarray(0,4194304))));
