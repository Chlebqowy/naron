// Run a real bridge and a local ACP fixture in a disposable Termux-style home.
// node tools/bridge-crash-test.mjs
import assert from 'node:assert/strict';
import { spawn, execFileSync } from 'node:child_process';
import { once } from 'node:events';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { setTimeout as sleep } from 'node:timers/promises';
import { flowContinuePrompt } from '../bridge/session-flow.mjs';

const home = fs.mkdtempSync(path.join(os.tmpdir(), 'naron-crash-'));
const bridge = path.resolve(import.meta.dirname, '../bridge/server.mjs');
const port = 20000 + process.pid % 20000;
const env = { HOME: home, PATH: process.env.PATH, TERMUX_VERSION: 'test', AGY_BIN: path.join(home, 'agy'),
  XDG_STATE_HOME: home, NARON_PORT: String(port), NARON_INSTANCE: 'testing' };
const file = path.join(home, 'naron-testing/sessions.json');
const saved = () => JSON.parse(fs.readFileSync(file, 'utf8')).sessions.find(s => s.id === 'probe');
const prompts = () => fs.readFileSync(path.join(home, 'prompts'), 'utf8').trim().split('\n').map(line => JSON.parse(line));
fs.writeFileSync(env.AGY_BIN, `#!${process.execPath}
const fs = require('node:fs');
if (process.argv[2] !== 'acp') { console.log('agy 1.0.0'); process.exit(0); }
const send = msg => console.log(JSON.stringify({ jsonrpc: '2.0', ...msg }));
require('node:readline').createInterface({ input: process.stdin }).on('line', line => {
  const { id, method, params } = JSON.parse(line);
  if (method === 'session/prompt') {
    fs.appendFileSync(process.env.HOME + '/prompts', JSON.stringify(params) + '\\n');
    send({ method: 'session/update', params: { sessionId: params.sessionId,
      update: { sessionUpdate: 'agent_message_chunk', content: { type: 'text', text: 'working' } } } });
    return; // Stay mid-turn until the bridge dies.
  }
  send({ id, result: method === 'session/new' ? { sessionId: 'probe' } : {} });
});
`, { mode: 0o755 });

let child;
async function start() {
  child = spawn(process.execPath, [bridge], { env, stdio: ['ignore', 'ignore', 'inherit'] });
  for (let i = 0; i < 100; i++) {
    await sleep(70);
    assert.equal(child.exitCode, null, 'bridge quit during startup');
    const ws = new WebSocket(`ws://127.0.0.1:${port}/ws`);
    if (await new Promise(resolve => {
      ws.onopen = () => resolve(true);
      ws.onerror = () => resolve(false);
    })) return ws;
  }
  throw Error('bridge failed to listen');
}
async function crash() {
  const exited = once(child, 'exit');
  child.kill('SIGKILL');
  await exited;
}
function receive(ws, type) {
  return new Promise((resolve, reject) => {
    const timer = setTimeout(() => reject(Error('waiting for ' + type)), 10000);
    ws.onmessage = e => {
      const msg = JSON.parse(e.data);
      if (msg.type !== type && msg.type !== 'bridge:error') return;
      clearTimeout(timer);
      if (msg.type === 'bridge:error') reject(Error(msg.message));
      else resolve(msg);
    };
  });
}
try {
  let ws = await start();
  ws.send(JSON.stringify({ type: 'session:new', backend: 'agy', title: 'Probe', cwd: home }));
  await receive(ws, 'session:created');
  ws.send(JSON.stringify({ type: 'session:prompt', sessionId: 'probe', text: 'original', readOnly: true }));
  await receive(ws, 'acp:update');
  assert.equal(saved().flow.turn.seen, true);
  await crash();
  const before = fs.readFileSync(file, 'utf8');
  execFileSync(process.execPath, [bridge, '--git-job', 'syncAll'], { env, input: '{}' });
  assert.equal(fs.readFileSync(file, 'utf8'), before, 'Git worker rewrote a checkpoint');
  ws = await start();
  await sleep(400);
  await crash();
  assert.equal(saved().flow.turn.seen, true, 'second crash lost pending continuation');
  ws = await start();
  await receive(ws, 'acp:update');
  assert.equal(saved().readOnly, true);
  assert.equal(saved().flow.turn.resumes, 1);
  await crash();
  ws = await start();
  await sleep(3600);
  assert.equal(saved().flow?.turn, undefined);
  const calls = prompts();
  assert.equal(calls.length, 2);
  assert.equal(calls[1].sessionId, 'probe');
  assert.ok(calls[1].prompt[0].text.endsWith(flowContinuePrompt()));
  console.log('ok   SIGKILL, Git worker, second startup crash, one read-only continuation and no duplicate');
} finally {
  if (child?.exitCode === null && !child.signalCode) await crash();
  fs.rmSync(home, { recursive: true, force: true });
}
