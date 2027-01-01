// Run after :app:bundleBridge, or pass an extracted APK's assets/bridge directory.
// Only npm dependencies and the bundled server are visible to the test process.
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import { once } from 'node:events';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';

const root = path.resolve(import.meta.dirname, '..');
const assets = process.argv[2] || path.join(root, 'android/app/build/generated/naron-bridge-assets/bridge');
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'naron-apk-'));
const port = 20000 + process.pid % 20000;
const clients = [];
let server;
let diagnostics = '';
try {
  assert.ok(fs.statSync(path.join(assets, 'codex-approval.mjs')).size, 'missing launch repair asset');
  fs.copyFileSync(path.join(assets, 'server.mjs'), path.join(home, 'server.mjs'));
  fs.symlinkSync(path.join(root, 'bridge/node_modules'), path.join(home, 'node_modules'), 'dir');
  const state = path.join(home, 'naron-testing');
  fs.mkdirSync(state);
  fs.writeFileSync(path.join(state, 'sessions.json'), JSON.stringify({ sessions: [{ id: 'old', backend: 'agy', cwd: home }] }));
  for (const name of ['agy', 'claude', 'codex', 'kimi', 'micro']) {
    fs.writeFileSync(path.join(home, name), `#!/bin/sh
mkdir "$HOME/busy" 2>/dev/null || { echo overlap >> "$HOME/calls"; exit 1; }
echo "${name} $1" >> "$HOME/calls"
sleep 0.1
rmdir "$HOME/busy"
echo '1.2.3'
`, { mode: 0o755 });
  }
  server = spawn(process.execPath, ['server.mjs'], {
    cwd: home, stdio: ['ignore', 'ignore', 'pipe'],
    env: { HOME: home, XDG_STATE_HOME: home, TERMUX_VERSION: 'test', NARON_INSTANCE: 'testing',
      NARON_PORT: String(port), PATH: home + path.delimiter + process.env.PATH },
  });
  server.stderr.on('data', chunk => { diagnostics += chunk; });
  for (let i = 0; i < 80; i++) {
    await sleep(100);
    assert.equal(server.exitCode, null, diagnostics);
    if (await fetch(`http://127.0.0.1:${port}/health`).then(r => r.ok, () => false)) break;
  }
  const hellos = [1, 2].map(() => new Promise((resolve, reject) => {
    const ws = new WebSocket(`ws://127.0.0.1:${port}/ws`);
    clients.push(ws);
    ws.onerror = reject;
    ws.onmessage = e => { if (JSON.parse(e.data).type === 'bridge:hello') resolve(); };
    setTimeout(() => reject(Error('missing hello')), 5000).unref();
  }));
  await Promise.all(hellos);
  await sleep(3200);
  const calls = fs.readFileSync(path.join(home, 'calls'), 'utf8').trim().split('\n');
  assert.ok(!calls.includes('overlap') && !calls.includes('agy acp'), calls.join(', '));
  for (const cmd of ['claude --version', 'codex --version', 'kimi --version', 'codex login', 'claude auth']) {
    assert.equal(calls.filter(c => c === cmd).length, 1, cmd + ': ' + calls.join(', '));
  }
  assert.equal(server.exitCode, null, diagnostics);
  console.log('ok   standalone APK server, two clients, serialized probes and no idle ACP');
} finally {
  for (const ws of clients) ws.close();
  if (server?.exitCode === null && !server.signalCode) {
    server.kill();
    await once(server, 'exit');
  }
  fs.rmSync(home, { recursive: true, force: true });
}
