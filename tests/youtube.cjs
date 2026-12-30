// Exercise the MAIN-world metadata reader and isolated button together.
const {test} = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const vm = require('node:vm');
const script = name => fs.readFileSync(require.resolve('../extension/'+name+'.js'),'utf8');
const id = 'abcdefghijk';

function page(list = 'demo') {
  const events = {}, controls = {}, attrs = {}, sent = [];
  const rect = {width:840,height:510,top:60,left:40,bottom:570,right:880};
  const element = () => ({
    hidden:true, style:{}, children:[], isConnected:true,
    getBoundingClientRect:()=>rect,
    addEventListener(name,fn){this['on'+name]=fn},
    replaceChildren(){this.children=[]},
    append(child){this.children.push(child)},
    setAttribute(name,val){attrs[name]=val},
    getAttribute(name){return attrs[name]},
    removeAttribute(name){delete attrs[name]},
    dispatchEvent(ev){events[ev.type]({target:this})},
    attachShadow(){return {querySelector:s=>controls[s]??=element()}},
  });
  const player = {
    id:'movie_player',classList:{contains:()=>false},
    getVideoData:()=>({video_id:id,title:'Video title'}),
    getAvailableQualityLevels:()=>['hd720','medium','auto','bogus'],
    getPlayerResponse:()=>({videoDetails:{videoId:id},streamingData:{adaptiveFormats:[
      {qualityLabel:'1080p60',mimeType:'video/mp4',contentLength:'1000000',url:'https://example.org/private'},
      {qualityLabel:'1080p',mimeType:'video/webm'},
      {qualityLabel:'abc',height:99999,mimeType:'video/mp4'},
      {qualityLabel:'2160p',mimeType:'video/mp4',drmFamilies:['test']},
      {mimeType:'audio/mp4',contentLength:'400000'},
    ]}})
  };
  const video = {...element(),tagName:'VIDEO',closest:()=>player};
  const document = {title:'Window',querySelector(){},createElement:element,addEventListener(name,fn){events[name]=fn}};
  const location = new URL('https://www.youtube.com/watch?v='+id+'&list='+list+'&index=2');
  const chrome = {runtime:{sendMessage(msg,callback){
    if(msg.type==='settings') return callback({showButton:true,takeOver:true});
    sent.push(msg);callback({ok:true});
  }},storage:{onChanged:{addListener(){}}}};
  vm.runInNewContext(script('youtube'),{document,window:{}});
  vm.runInNewContext(script('content'),{document,window:{},location,chrome,URL,Event,
    innerWidth:1200,innerHeight:700,setTimeout(){},clearTimeout(){},addEventListener(){}});
  const menu=controls['.choices'];
  function open(){
    events.play({target:video});
    controls['.main'].onclick();
    return menu.children.map(b=>b.textContent);
  }
  return {sent,player,open,menu,attrs,location,controls};
}

test('YouTube offers actual player sizes and no stream URLs before the desktop request',()=>{
  const {sent,open,menu,attrs}=page();
  assert.deepEqual(open(),['1080p','720p','360p','Audio only · M4A','Audio only · MP3','More options in anydl…']);
  assert.equal(sent.length,0);
  assert.equal(attrs['data-anydl-info'],undefined);
  menu.children[1].onclick({isTrusted:true});
  assert.equal(sent.length,1);
  const [request]=sent;
  assert.equal(request.pageUrl,'https://www.youtube.com/watch?v='+id);
  assert.equal(request.video.selected,'v720');
  assert.equal(request.video.qualities[0].size,1400000);
  assert.equal(request.title,'Video title');
  assert.doesNotMatch(JSON.stringify(request),/private/);
});
test('player level fallback, audio and playlist actions stay separate',()=>{
  const {sent,player,open,menu}=page();
  player.getPlayerResponse=()=>null;
  assert.deepEqual(open().slice(0,2),['720p','360p']);
  menu.children[2].onclick({isTrusted:true});
  assert.equal(sent[0].video.selected,'m4a');
  const playlist=page();
  playlist.open();
  playlist.controls['.alt'].onclick();
  assert.match(playlist.sent[0].pageUrl,/playlist\?list=demo/);
  // A Mix has no playlist page, so its video goes along.
  const mix=page('RDMM');
  mix.open();
  mix.controls['.alt'].onclick();
  assert.match(mix.sent[0].pageUrl,new RegExp('watch\\?v='+id+'&list=RDMM$'));
});
test('ignore stale players, synthetic choices and navigation while the menu is open',()=>{
  const {sent,player,open,menu,location}=page();
  open();
  menu.children[0].onclick({isTrusted:false});
  location.search='?v=12345678901';
  menu.children[0].onclick({isTrusted:true});
  assert.equal(sent.length,0);
  player.getVideoData=()=>({video_id:'12345678901'});
  assert.deepEqual(open(),['Find qualities in anydl…']);
});
