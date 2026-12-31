'use strict';
/* The "Download complete" window. Shows the newest one; without Tauri (opened
   in a normal browser) it shows an example. */
const $ = s => document.querySelector(s);
const T = window.__TAURI__;
const example = { dark: location.hash === '#dark', jobs: [
  { id: 2, name: 'Big Buck Bunny 60fps 4K.mp4', size: 100559872, url: 'https://www.youtube.com/watch?v=aqz-KE-bpKQ', path: 'C:\\Users\\you\\Downloads\\Video\\Big Buck Bunny 60fps 4K.mp4' },
  { id: 1, name: 'manual.pdf', size: 4096, url: 'https://example.com/manual.pdf', path: 'C:\\Users\\you\\Downloads\\manual.pdf' }] };
const call = (cmd, args) => T ? T.core.invoke(cmd, args) : Promise.resolve(cmd === 'finished_downloads' ? example : console.log(cmd, args));
const size = b => { const i = b < 1024 ? 0 : Math.min(3, Math.floor(Math.log2(b) / 10)); return (b / 1024 ** i).toFixed(i && b / 1024 ** i < 100 ? 1 : 0) + ' ' + ['B', 'KB', 'MB', 'GB'][i]; };

let job = null;
async function draw(){
  const { jobs, dark } = await call('finished_downloads');
  document.documentElement.classList.toggle('dark', dark);
  job = jobs[0];
  if(!job) return done();
  $('#fName').textContent = $('#fName').title = job.name;
  $('#fSize').textContent = job.size ? size(job.size) + ' downloaded' : 'Downloaded';
  $('#fUrl').value = job.url;
  $('#fPath').value = job.path;
  const more = jobs.length - 1;
  $('#fMore').hidden = !more;
  $('#fMore').textContent = `${more} more finished. Show all in anydl`;
}
const done = (list = false) => call('finished_done', { list });
$('#fOpen').onclick = async () => { await call('open_file', { id: job.id }); done(); };
$('#fFolder').onclick = async () => { await call('open_folder', { id: job.id }); done(); };
$('#fClose').onclick = () => done();
$('#fMore').onclick = () => done(true);
$('#fOff').onchange = e => call('show_finished', { on: !e.target.checked }).catch(() => { e.target.checked = !e.target.checked; });
addEventListener('keydown', e => { if(e.key === 'Escape') done(); });
if(T) T.event.listen('finished-changed', draw).then(draw); else draw();
