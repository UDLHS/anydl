// Exercise the production UI handlers without WebView or network access.
const {test}=require('node:test');
const assert=require('node:assert/strict');
const fs=require('node:fs');
const vm=require('node:vm');

async function desktop(){
  const source=fs.readFileSync(require.resolve('../app/ui/app.js'),'utf8');
  const handlers={}, controls={}, calls=[], requests=[], inbox=[{token:1,sent:1,url:'https://example.org/old'}];
  const jobs=[{id:32,name:'data.csv',status:'running',kind:'file',size:0,done:1024*500,
    response:'HTTP 200 · Content-Length: absent',resume_reason:'No usable byte range returned',
    segs:[[0,0,1024*500]]}];
  const observed=[], events={}, intervals=new Map();
  const element=id=>controls[id]??={
    children:[],style:{},replaceChildren(){},value:'',dataset:{},classList:{add(){},remove(){},toggle(){},contains(){return false}},
    getBoundingClientRect(){return {width:550,height:480,top:20,left:20}}
  };
  const invoke=async(cmd,args)=>{
    calls.push([cmd,args?.ids?.[0]]);
    if(cmd==='get_settings')return {setup_done:true,clipboard_watch:true};
    if(cmd==='list_downloads')return jobs;
    if(cmd==='browser_inbox')return inbox;
    if(cmd==='browser_file')return {kind:'file',url:args.url,category:'Documents',filename:args.filename,size:args.size};
    if(cmd==='dir_for')return 'C:\\Downloads\\'+args.category;
    if(cmd==='tools_status')return {tools:[]};
    if(cmd==='pick_folder')return 'D:\\Files';
    if(cmd==='add_download'){requests.push(args.req);return [32]}
    if(cmd==='dismiss_link')inbox.splice(inbox.findIndex(e=>e.token===args.token),1);
    if(cmd==='pause')jobs[0].status='paused';
    if(cmd==='resume')jobs[0].status='running';
    if(cmd==='remove')jobs.splice(0);
  };
  const dialogs=['#dInfo','#dProg'].map(element);
  const row=element('row'), props=element('props');
  row.dataset.id='32';
  props.dataset.act='props';
  props.addEventListener=(name,fn)=>props[name]=fn;
  const docEvents={};
  const document={documentElement:element('html'),querySelector:element,
    querySelectorAll:s=>s==='.dlg'?dialogs:s==='.dlg.show'?dialogs.filter(d=>d.shown):
      s==='#rows tr'?[row]:s==='[data-act]'?[props]:[],
    addEventListener:(name,fn,capture)=>{docEvents[name]={fn,capture}}};
  for(const d of dialogs){
    d.classList={add(){d.shown=true},remove(){d.shown=false},contains(){return d.shown}};
  }
  const window={__TAURI__:{event:{listen:(e,fn)=>handlers[e]=fn},core:{invoke}}};
  const api=vm.runInNewContext(source+'\n({progress:async id=>{await refresh();openProg(id)},hide,openInfo,keepVisible})',{
    document,window,innerWidth:1000,innerHeight:760,addEventListener:(name,f)=>events[name]=f,
    setInterval:(fn,ms)=>intervals.set(ms,fn),setTimeout,queueMicrotask,
    ResizeObserver:class {observe(d){observed.push(d)}},
  });
  await settle();
  return {...api,jobs,calls,controls,requests,inbox,observed,events,docEvents,intervals,fire:(event,payload)=>handlers[event]({payload})};
}
test('old prompts remain available and the arriving browser job opens progress',async()=>{
  const {fire,jobs,controls,calls,progress}=await desktop();
  await fire('inbox-changed');
  assert.equal(controls['#inbox'].hidden,false);
  assert.equal(calls.filter(([cmd])=>cmd==='browser_inbox').length,2);
  await progress(32);
  assert.equal(controls['#pTitle'].textContent,'500 KB data.csv');
  assert.match(controls['#pHeaders'].textContent,/Content-Length: absent/);
  assert.doesNotMatch(controls['#pConn'].innerHTML,/Finished|Part received/);
  assert.equal(controls['#pPause'].disabled,false);
  assert.equal(controls['#pContinue'].disabled,true);
  assert.equal(controls['#pCancel'].style.display,'');
  await controls['#pPause'].onclick();
  await new Promise(resolve=>setImmediate(resolve));
  assert.equal(controls['#pContinue'].disabled,false);
  await controls['#pContinue'].onclick();
  assert.equal(jobs[0].status,'running');
  await controls['#pCancel'].onclick();
  assert.deepEqual(calls.filter(([cmd])=>['pause','resume','remove'].includes(cmd)),[['pause',32],['resume',32],['remove',32]]);
});
test('only a published job reads 100 percent',async()=>{
  const {progress,jobs,controls}=await desktop();
  jobs[0].size=100000000;
  await progress(32);
  assert.match(controls['#pTitle'].textContent,/^<1%/);
  jobs[0].done=jobs[0].size;
  await progress(32);
  assert.match(controls['#pTitle'].textContent,/^99%/);
  jobs[0].status='done';
  await progress(32);
  assert.match(controls['#pTitle'].textContent,/^100%/);
});
const settle=()=>new Promise(resolve=>setImmediate(resolve));
async function prompt(){
  const ui=await desktop();
  ui.inbox.push({kind:'download',token:999,url:'https://example.org/pluginfile.php',filename:'Guide.pdf',size:400,sent:Date.now()/1000});
  await ui.fire('inbox-changed');
  await settle();
  assert.equal(ui.controls['#infoPath'].value,'C:\\Downloads\\Guide.pdf');
  assert.equal(ui.requests.length,0);
  assert.ok(!ui.calls.some(([c])=>c==='inspect_link'));
  return ui;
}
test('browser PDF waits for Start, keeps the rename and folder and submits once',async()=>{
  const {controls,requests}=await prompt();
  const input=controls['#infoPath'];
  input.value='C:\\Downloads\\Course.pdf';
  input.oninput();
  await controls['#infoBrowse'].onclick();
  assert.equal(input.value,'D:\\Files\\Course.pdf');
  await Promise.all([controls['#startDl'].onclick(),controls['#startDl'].onclick()]);
  assert.equal(requests.length,1);
  const r=requests[0];
  assert.deepEqual([r.start,r.name,r.dir,r.token,r.size],[true,'Course.pdf','D:\\Files\\',999,400]);
});
test('Cancel dismisses without creating a job',async()=>{
  const {hide,calls,requests}=await prompt();
  hide('#dInfo');
  await settle();
  assert.equal(requests.length,0);
  assert.ok(calls.some(([c])=>c==='dismiss_link'));
});
test('Download Later queues one stopped job',async()=>{
  const {controls,requests}=await prompt();
  await controls['#later'].onclick();
  assert.equal(requests.length,1);
  assert.equal(requests[0].start,false);
});
test('YouTube selection skips remote inspection and preselects the requested quality',async()=>{
  const {openInfo,controls,calls,requests}=await desktop();
  const id='abcdefghijk', url='https://www.youtube.com/watch?v='+id;
  await openInfo(url,{kind:'video',title:'Music / live',token:7,video:{id,selected:'v720',qualities:[{height:1080},{height:720}]}});
  await settle();
  assert.ok(!calls.some(([cmd])=>cmd==='inspect_link'));
  assert.match(controls['#infoBody'].innerHTML,/chip on" data-q="v720"/);
  assert.match(controls['#infoPath'].value,/Music _ live\.mp4$/);
  assert.equal(requests.length,0);
  controls['#qual .chip.on'].dataset.q='v720';
  await controls['#startDl'].onclick();
  assert.equal(requests[0].quality,720);
});
test('multi-paste presents each file for confirmation',async()=>{
  const {openInfo,hide,requests,calls}=await desktop();
  await openInfo('https://example.org/a.pdf\nhttps://example.org/b.pdf');
  hide('#dInfo');
  await settle();
  assert.equal(calls.filter(([cmd])=>cmd==='browser_file').length,2);
  assert.equal(requests.length,0);
});
test('growing transfer details stay inside the window',async()=>{
  const {keepVisible}=await desktop();
  const dialog={style:{},getBoundingClientRect:()=>({top:130,left:200,width:618,height:720})};
  keepVisible(dialog);
  assert.equal(dialog.style.top,'30px');
  assert.equal(dialog.style.left,'200px');
});
test('multiple Chrome clicks wait their turn and keep separate tokens',async()=>{
  const {controls,requests,inbox,fire,hide}=await prompt();
  inbox.push({kind:'download',token:1000,url:'https://example.org/b',filename:'Second.pdf',size:800,sent:Date.now()/1000});
  await fire('inbox-changed');
  assert.match(controls['#infoPath'].value,/Guide.pdf$/);
  hide('#dInfo');
  await settle();
  assert.match(controls['#infoPath'].value,/Second.pdf$/);
  await controls['#later'].onclick();
  assert.equal(requests.length,1);
  assert.equal(requests[0].token,1000);
});
test('an empty filename cannot start a job',async()=>{
  const {controls,requests}=await prompt();
  controls['#infoPath'].value='C:/Downloads/';
  await controls['#startDl'].onclick();
  assert.equal(requests.length,0);
  assert.equal(controls['#startDl'].disabled,false);
});
test('full WebView startup renders history and registers resizing and browser events',async()=>{
  const {controls,observed,events,intervals,fire,inbox,requests}=await desktop();
  assert.match(controls['#heads'].innerHTML,/File Name/);
  assert.match(controls['#side'].innerHTML,/All Downloads/);
  assert.match(controls['#rows'].innerHTML,/data\.csv/);
  assert.equal(controls['#sCount'].textContent,1);
  assert.deepEqual(observed,[controls['#dInfo'],controls['#dProg']]);
  assert.ok(intervals.has(500) && intervals.has(5000));
  events.resize();
  inbox.push({kind:'download',token:2,url:'https://example.org/p',filename:'Lecture.pdf',sent:Date.now()/1000});
  await fire('inbox-changed');
  await settle();
  assert.equal(controls['#dInfo'].shown,true);
  events.resize();
  assert.equal(controls['#dInfo'].style.top,'20px');
  assert.match(controls['#infoPath'].value,/Lecture\.pdf$/);
  assert.equal(requests.length,0);
});
test('Browser requests reopens the newest missed confirmation first',async()=>{
  const {controls,inbox,requests}=await desktop();
  inbox.push({kind:'download',token:3,url:'https://example.org/missed',filename:'Missed.pdf',sent:5});
  await controls['#inbox'].onclick();
  await settle();
  assert.equal(controls['#dInfo'].shown,true);
  assert.match(controls['#infoPath'].value,/Missed\.pdf$/);
  assert.equal(requests.length,0);
});

async function menuFixture(){
  const ui=await desktop();
  const {controls,docEvents}=ui;
  const ctx=controls['#ctx']??= {style:{}};
  ctx.offsetWidth=190;
  ctx.offsetHeight=270;
  const open=()=>{
    controls.row.onmousedown({button:2});
    controls.row.oncontextmenu({preventDefault(){},clientX:900,clientY:690});
    assert.equal(ctx.style.display,'block');
  };
  const press=inside=>docEvents.pointerdown.fn({target:{closest:s=>s===inside}});
  const escape=()=>docEvents.keydown.fn({key:'Escape',target:{matches:()=>false}});
  return {...ui,open,press,escape,ctx};
}
test('outside press dismisses the context menu before row replacement without a click',async()=>{
  const {open,press,ctx,controls,docEvents,calls}=await menuFixture();
  open();
  assert.equal(docEvents.pointerdown.capture,true);
  const count=calls.length;
  press('#rows');
  assert.equal(ctx.style.display,'none');
  controls.row.onmousedown({button:0});
  assert.equal(calls.length,count);
  open();
  press('#menu');
  assert.equal(ctx.style.display,'none');
});
test('presses inside the context menu still reach Properties',async()=>{
  const {open,press,ctx,controls}=await menuFixture();
  open();
  press('#ctx');
  assert.equal(ctx.style.display,'block');
  await controls.props.click();
  assert.equal(ctx.style.display,'none');
  assert.equal(controls['#dProg'].shown,true);
});
test('Escape closes the context menu first, and focus loss, resize and scroll dismiss it',async()=>{
  const {open,escape,ctx,controls,events,progress}=await menuFixture();
  await progress(32);
  for(const dismiss of [escape,events.blur,events.resize,controls['#scroll'].onscroll]){
    open();
    dismiss();
    assert.equal(ctx.style.display,'none');
    assert.equal(controls['#dProg'].shown,true);
  }
});
