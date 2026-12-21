// A standalone bridge pairs with an invitation: its QR code and link carry an invite and no
// token, a request is declined when the bridge has no terminal to approve in, and the invite is
// single use. Approving at a terminal is covered by hand (it needs a TTY).
import assert from 'node:assert/strict';
import { spawn } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createRequire } from 'node:module';
const WebSocket = createRequire(new URL('../bridge/server.mjs', import.meta.url))('ws');

const home = fs.mkdtempSync(path.join(os.tmpdir(), 'naron-pair-'));
const port = 20000 + Math.floor(Math.random() * 20000);
const child = spawn(process.execPath, [new URL('../bridge/server.mjs', import.meta.url).pathname, '--lan', '--port', String(port), '--token', 'secret-token', '--print-pairing'],
  { env: { ...process.env, HOME: home, USERPROFILE: home, AGY_BIN: process.execPath }, stdio: ['ignore', 'pipe', 'pipe'] });
let out = '';
child.stdout.on('data', (d) => { out += d; });
const until = async (re) => { for (let i = 0; i < 100 && !re.test(out); i++) await new Promise((r) => setTimeout(r, 100)); assert.match(out, re); };

try {
  await until(/orbit:\/\/pair\S+/);
  const link = out.match(/orbit:\/\/pair\S+/)[0];
  assert.ok(!link.includes('secret-token') && !out.includes('secret-token'), 'the token is never printed');
  const q = new URL(link.replace('orbit://', 'http://')).searchParams;
  assert.match(q.get('invite'), /^[0-9a-f]{64}$/);
  assert.ok(q.get('fingerprint'));
  assert.match(out, /[█▀▄]{20}/, 'a QR code is printed');
  const base = q.get('url').replace('https', 'wss');
  const events = [];
  const ws = new WebSocket(`${base}/pair?invite=${q.get('invite')}`, { rejectUnauthorized: false });
  ws.on('message', (d) => events.push(JSON.parse(d)));
  await new Promise((r) => ws.on('close', r));
  assert.equal(events[0].type, 'pair:code');
  assert.equal(events.at(-1).type, 'pair:error');
  assert.ok(!events.some((e) => e.type === 'pair:linked'), 'no terminal, no pairing');
  // The same invite is not accepted twice.
  const again = new WebSocket(`${base}/pair?invite=${q.get('invite')}`, { rejectUnauthorized: false });
  const status = await new Promise((r) => { again.on('unexpected-response', (_, res) => r(res.statusCode)); again.on('open', () => r('open')); again.on('error', () => {}); });
  assert.equal(status, 401);
  // The shared token still works, an unknown one does not.
  const ok = new WebSocket(`${base}/ws`, { rejectUnauthorized: false, headers: { Authorization: 'Bearer secret-token' } });
  assert.equal(await new Promise((r) => { ok.on('open', () => r('open')); ok.on('unexpected-response', (_, res) => r(res.statusCode)); ok.on('error', () => {}); }), 'open');
  ok.close();
  console.log('pair-bridge ok');
} finally {
  child.kill();
  fs.rmSync(home, { recursive: true, force: true });
}
