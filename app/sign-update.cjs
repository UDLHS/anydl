// Signs a built installer and writes latest.json next to it. Installed copies
// of anydl read that file to update themselves, so attach both to the release.
// Usage: node app/sign-update.cjs PATH\anydl_0.2.0_x64-setup.exe PATH\anydl-updates.key [address of the installer]
const { execFileSync } = require('child_process');
const fs = require('fs'), path = require('path');

const [installer, key, link] = process.argv.slice(2);
const version = path.basename(installer || '').match(/^anydl_(.+)_x64-setup\.exe$/)?.[1];
if (!version || !key) throw new Error('Give the installer and the key');
const password = fs.readFileSync(key.replace(/\.key$/, '.password.txt'), 'utf8').trim();
execFileSync('npx --yes @tauri-apps/cli@2 signer sign', ['-f', `"${path.resolve(key)}"`, '--app-version', version, `"${path.resolve(installer)}"`], {
  shell: true, stdio: ['ignore', 'ignore', 'inherit'], env: { ...process.env, TAURI_SIGNING_PRIVATE_KEY_PASSWORD: password },
});
const signature = fs.readFileSync(installer + '.sig', 'utf8').trim();
fs.rmSync(installer + '.sig');
const url = link || `https://github.com/UDLHS/anydl/releases/download/v${version}/${path.basename(installer)}`;
const file = path.join(path.dirname(installer), 'latest.json');
fs.writeFileSync(file, JSON.stringify({ version, platforms: { 'windows-x86_64': { url, signature } } }, null, 2) + '\n');
console.log(`Wrote ${file}`);
