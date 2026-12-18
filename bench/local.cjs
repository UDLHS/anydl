// Local, repeatable download benchmark. Everything runs on 127.0.0.1: no
// internet traffic. Usage (build the release CLI first):
//
//   node bench/local.cjs --label after [--repeats 3] [--quick] [--seed 1]
//                         [--baseline path\to\older\anydl.exe]
//
// --baseline adds the same anydl runs with another build (for before/after).
// Put both builds in the same folder: Windows can start programs from some
// folders (such as cargo's target folder) far slower than from others,
// which here added about 150 ms to every run.
// Each case serves deterministic data from a local server with one of four
// behaviours, runs every tool on it in a shuffled order, checks the output's
// SHA-256 against the source independently, and writes a JSON report to
// bench/results/ (old reports are kept; nothing is overwritten).
'use strict';
const http = require('node:http');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const {spawn, spawnSync} = require('node:child_process');
const {createHash} = require('node:crypto');
const {once} = require('node:events');
const {setTimeout: delay} = require('node:timers/promises');

const args = process.argv.slice(2);
const opt = (name, def) => { const i = args.indexOf('--' + name); return i >= 0 ? args[i + 1] : def; };
const label = opt('label', 'run');
const repeats = +opt('repeats', 3);
const seed = +opt('seed', 1);
const quick = args.includes('--quick');

const root = path.resolve(__dirname, '..');
const cli = path.resolve(opt('cli', path.join(root, 'engine/target/release', process.platform === 'win32' ? 'anydl.exe' : 'anydl')));
const baseline = opt('baseline', null) && path.resolve(opt('baseline'));
if (!fs.existsSync(cli)) { console.error('Build the CLI first: cargo build --release (in engine/)'); process.exit(1); }
const curl = (() => { const r = spawnSync('curl', ['--version']); return r.status === 0 ? 'curl' : null; })();

const KB = 1024, MB = 1024 * KB;
// Per-connection cap for the "throttled" server: where more connections help.
const PER_CONN = 4 * MB;
const sizes = quick ? [100 * KB, 1 * MB, 10 * MB] : [100 * KB, 1 * MB, 10 * MB, 100 * MB];
const modes = {
  ranges: {ranges: true, latency: 0, perConn: 0},
  noranges: {ranges: false, latency: 0, perConn: 0},
  latency: {ranges: true, latency: 40, perConn: 0},   // 40 ms before each response
  throttled: {ranges: true, latency: 0, perConn: PER_CONN},
};

function rng(s) { let x = s >>> 0 || 1; return () => { x ^= x << 13; x >>>= 0; x ^= x >>> 17; x ^= x << 5; x >>>= 0; return x; }; }
function data(size, s) { const r = rng(s * 7919 + size); const b = Buffer.allocUnsafe(size); for (let i = 0; i + 4 <= size; i += 4) b.writeUInt32LE(r(), i); for (let i = size & ~3; i < size; i++) b[i] = r() & 255; return b; }
const sha = b => createHash('sha256').update(b).digest('hex');
function shuffle(a, r) { for (let i = a.length - 1; i > 0; i--) { const j = r() % (i + 1); [a[i], a[j]] = [a[j], a[i]]; } return a; }

async function serve(body, mode, stats) {
  const etag = '"' + sha(body).slice(0, 16) + '"';
  const server = http.createServer(async (req, res) => {
    stats.requests++;
    if (mode.latency) await delay(mode.latency);
    const m = mode.ranges && /^bytes=(\d+)-(\d*)$/.exec(req.headers.range || '');
    let start = 0, end = body.length - 1, status = 200;
    const headers = {'Content-Type': 'application/octet-stream'};
    if (mode.ranges) { headers['Accept-Ranges'] = 'bytes'; headers.ETag = etag; }
    if (m) {
      start = +m[1]; end = m[2] ? Math.min(+m[2], body.length - 1) : body.length - 1; status = 206;
      if (start > end) { res.writeHead(416, {'Content-Range': `bytes */${body.length}`}); res.end(); return; }
      headers['Content-Range'] = `bytes ${start}-${end}/${body.length}`;
    }
    headers['Content-Length'] = end - start + 1;
    res.writeHead(status, headers);
    if (req.method === 'HEAD') { res.end(); return; }
    const step = 64 * KB;
    const t0 = Date.now();
    let sent = 0;
    for (let p = start; p <= end && !res.destroyed; p += step) {
      const chunk = body.subarray(p, Math.min(end + 1, p + step));
      stats.served += chunk.length;
      sent += chunk.length;
      if (!res.write(chunk)) await once(res, 'drain').catch(() => {});
      if (mode.perConn) { const due = t0 + (sent / mode.perConn) * 1000 - Date.now(); if (due > 0) await delay(due); }
    }
    res.end();
  });
  server.on('connection', () => stats.connections++);
  server.listen(0, '127.0.0.1');
  await once(server, 'listening');
  return server;
}

const fixed8 = (url, dir) => ['--fixed', '-n', '8', '--single-ip', '-o', dir, '--name', 'out.bin', url];
const adaptive = (url, dir) => ['--single-ip', '-o', dir, '--name', 'out.bin', url];
const tools = [
  {name: 'anydl fixed 8', args: fixed8},
  {name: 'anydl adaptive', args: adaptive},
  ...(baseline ? [{name: 'baseline fixed 8', exe: baseline, args: fixed8}, {name: 'baseline adaptive', exe: baseline, args: adaptive}] : []),
  ...(curl ? [{name: 'curl', exe: 'curl', args: (url, dir) => ['-s', '-f', '-o', path.join(dir, 'out.bin'), url]}] : []),
];

function run(exe, argv) {
  return new Promise(resolve => {
    const t0 = process.hrtime.bigint();
    const child = spawn(exe, argv, {windowsHide: true, stdio: ['ignore', 'ignore', 'pipe'], env: {...process.env, NO_COLOR: '1'}});
    let err = '';
    child.stderr.on('data', d => { if (err.length < 4000) err += d; });
    child.on('exit', code => resolve({ms: Number(process.hrtime.bigint() - t0) / 1e6, code, err}));
  });
}

(async () => {
  const r = rng(seed);
  const cases = [];
  for (const size of sizes) for (const [mode, m] of Object.entries(modes)) {
    if (!m.ranges && m.perConn) continue;
    for (const tool of tools) for (let i = 0; i < repeats; i++) cases.push({size, mode, tool: tool.name, i});
  }
  shuffle(cases, r);
  const bodies = new Map(sizes.map(s => [s, data(s, seed)]));
  // Warm-up, not measured: the first start of a new executable is slowed by
  // the OS (antivirus scan, cold file cache).
  for (const tool of tools) {
    const stats = {requests: 0, served: 0, connections: 0};
    const server = await serve(bodies.get(sizes[0]), modes.ranges, stats);
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'anydl-bench-'));
    await run(tool.exe || cli, tool.args(`http://127.0.0.1:${server.address().port}/f.bin`, dir));
    server.closeAllConnections(); server.close();
    fs.rmSync(dir, {recursive: true, force: true});
  }
  const results = [];
  let n = 0;
  for (const c of cases) {
    n++;
    const body = bodies.get(c.size);
    const stats = {requests: 0, served: 0, connections: 0};
    const server = await serve(body, modes[c.mode], stats);
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'anydl-bench-'));
    const tool = tools.find(t => t.name === c.tool);
    const url = `http://127.0.0.1:${server.address().port}/f.bin`;
    const res = await run(tool.exe || cli, tool.args(url, dir));
    server.closeAllConnections(); server.close();
    const out = path.join(dir, 'out.bin');
    const ok = res.code === 0 && fs.existsSync(out) && sha(fs.readFileSync(out)) === sha(body);
    fs.rmSync(dir, {recursive: true, force: true});
    results.push({...c, ms: +res.ms.toFixed(1), ok, code: res.code, ...stats, err: ok ? undefined : res.err.slice(-400)});
    process.stdout.write(`\r${n}/${cases.length} ${c.tool} ${c.mode} ${c.size}B ${res.ms.toFixed(0)}ms ${ok ? 'ok' : 'FAIL'}        `);
  }
  console.log();
  const summary = [];
  const key = x => `${x.size}|${x.mode}|${x.tool}`;
  for (const k of [...new Set(results.map(key))]) {
    const rs = results.filter(x => key(x) === k);
    const t = rs.map(x => x.ms).sort((a, b) => a - b);
    const [size, mode, tool] = k.split('|');
    summary.push({size: +size, mode, tool, runs: rs.length, failures: rs.filter(x => !x.ok).length,
      median_ms: t[t.length >> 1], min_ms: t[0], max_ms: t[t.length - 1],
      mb_per_s: +((+size / MB) / (t[t.length >> 1] / 1000)).toFixed(2),
      requests: Math.max(...rs.map(x => x.requests)), connections: Math.max(...rs.map(x => x.connections)),
      overhead: +(Math.max(...rs.map(x => x.served)) / +size).toFixed(3)});
  }
  summary.sort((a, b) => a.size - b.size || a.mode.localeCompare(b.mode) || a.tool.localeCompare(b.tool));
  const ver = exe => spawnSync(exe, ['--version'], {encoding: 'utf8'}).stdout.trim();
  const report = {label, when: new Date().toISOString(), cli: ver(cli), baseline: baseline && ver(baseline), seed, repeats, node: process.version, platform: `${os.type()} ${os.release()}`, cpu: os.cpus()[0].model, perConnLimit: PER_CONN, summary, results};
  const dir = path.join(__dirname, 'results');
  fs.mkdirSync(dir, {recursive: true});
  const file = path.join(dir, `local-${report.when.replace(/[:.]/g, '-')}-${label}.json`);
  fs.writeFileSync(file, JSON.stringify(report, null, 1), {flag: 'wx'});
  console.log('| size | server | tool | median ms | min | max | MB/s | reqs | conns | bytes served / size | fails |');
  console.log('|---|---|---|---|---|---|---|---|---|---|---|');
  for (const s of summary) console.log(`| ${s.size >= MB ? s.size / MB + ' MB' : s.size / KB + ' KB'} | ${s.mode} | ${s.tool} | ${s.median_ms.toFixed(0)} | ${s.min_ms.toFixed(0)} | ${s.max_ms.toFixed(0)} | ${s.mb_per_s} | ${s.requests} | ${s.connections} | ${s.overhead} | ${s.failures} |`);
  console.log('report:', path.relative(root, file));
})();
