// Integration test for Kimi Code ACP, availability, models, TUI routing, and monthly quota shape.
//   node tools/kimi-test.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const root = path.join(here, '..');
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'naron-kimi-'));
const fake = path.join(home, 'fake-kimi.mjs');
const requests = path.join(home, 'requests.jsonl');
let server;
let ws;

const fakeSource = `import fs from 'node:fs';
const log = (value) => fs.appendFileSync(${JSON.stringify(requests)}, JSON.stringify(value) + '\\n');
if (process.argv.includes('provider')) {
  const row = (displayName, supportEfforts) => ({ displayName, supportEfforts, capabilities: ['image_in'] });
  console.log(JSON.stringify({ providers: { p: { apiKey: 'sk-private' } }, models: { 'kimi-code/k3.1-pro': row('K3.1 Pro', ['low', 'high', 'max']), 'kimi-code/k3.2-flash': row('K3.2 Flash', ['low', 'high', 'max']), 'kimi-code/k2': row('K2') } }));
  process.exit(0);
}
if (process.argv.includes('--version')) { console.log('kimi 1.2.3'); process.exit(0); }
let buffer = '';
let promptId = null;
const send = (value) => process.stdout.write(JSON.stringify(value) + '\\n');
process.stdin.setEncoding('utf8');
process.stdin.on('data', (chunk) => {
  buffer += chunk;
  let at;
  while ((at = buffer.indexOf('\\n')) >= 0) {
    const line = buffer.slice(0, at).trim(); buffer = buffer.slice(at + 1);
    if (!line) continue;
    const msg = JSON.parse(line); log(msg);
    if (msg.method === 'initialize') send({ jsonrpc: '2.0', id: msg.id, result: { agentInfo: { name: 'Kimi Code', version: '1.2.3' }, agentCapabilities: {} } });
    else if (msg.method === 'session/new') send({ jsonrpc: '2.0', id: msg.id, result: { sessionId: 'native-kimi-1', modes: { currentModeId: 'default' }, configOptions: [{ id: 'model', category: 'model', currentValue: 'kimi-code/k3.1-pro', options: [{ value: 'kimi-code/k3.1-pro', name: 'K3.1 Pro' }, { value: 'kimi-code/k3.2-flash', name: 'K3.2 Flash' }, { value: 'kimi-code/k2', name: 'K2' }] }] } });
    else if (msg.method === 'session/load') send({ jsonrpc: '2.0', id: msg.id, result: { modes: { currentModeId: 'default' } } });
    else if (['session/set_mode', 'session/set_model', 'session/set_config_option'].includes(msg.method)) send({ jsonrpc: '2.0', id: msg.id, result: {} });
    else if (msg.method === 'session/prompt') {
      promptId = msg.id;
      send({ jsonrpc: '2.0', method: 'session/request_permission', id: 'permission-1', params: { sessionId: msg.params.sessionId, toolCall: { toolCallId: 'tool-1', title: 'Run test' }, options: [{ optionId: 'allow', name: 'Allow', kind: 'allow_once' }, { optionId: 'deny', name: 'Deny', kind: 'reject_once' }] } });
    } else if (msg.id === 'permission-1' && msg.result && !msg.method) {
      send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId: 'native-kimi-1', update: { sessionUpdate: 'agent_message_chunk', content: { text: 'Kimi reply' } } } });
      send({ jsonrpc: '2.0', id: promptId, result: { stopReason: 'end_turn' } });
    }
  }
});
`;
fs.writeFileSync(fake, fakeSource);

const port = await new Promise((resolve) => {
  const listener = net.createServer();
  listener.listen(0, '127.0.0.1', () => {
    const value = listener.address().port;
    listener.close(() => resolve(value));
  });
});
const bin = process.platform === 'win32' ? path.join(home, 'kimi.cmd') : path.join(home, 'kimi');
if (process.platform === 'win32') {
  fs.writeFileSync(bin, `@echo off\r\n"${process.execPath}" "${fake}" %*\r\n`);
} else {
  fs.writeFileSync(bin, `#!/bin/sh\nexec "${process.execPath}" "${fake}" "$@"\n`, { mode: 0o755 });
}

let output = '';
try {
  server = spawn(process.execPath, [path.join(root, 'bridge', 'server.mjs'), '--host', '127.0.0.1', '--port', String(port), '--workspace', home], {
    cwd: path.join(root, 'bridge'),
    env: {
      ...process.env,
      HOME: home,
      USERPROFILE: home,
      APPDATA: path.join(home, 'AppData', 'Roaming'),
      LOCALAPPDATA: path.join(home, 'AppData', 'Local'),
      XDG_CONFIG_HOME: path.join(home, '.config'),
      XDG_DATA_HOME: path.join(home, '.local', 'share'),
      XDG_STATE_HOME: path.join(home, '.local', 'state'),
      KIMI_BIN: bin,
      AGY_BIN: path.join(home, 'missing-agy'),
      CLAUDE_BIN: path.join(home, 'missing-claude'),
      CODEX_BIN: path.join(home, 'missing-codex'),
    },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  server.stdout.on('data', (chunk) => { output += chunk; });
  server.stderr.on('data', (chunk) => { output += chunk; });

  for (let attempt = 0; attempt < 100; attempt++) {
    try {
      if ((await fetch(`http://127.0.0.1:${port}/health`)).ok) break;
    } catch {}
    if (attempt === 99) throw new Error('bridge did not start');
    await new Promise((resolve) => setTimeout(resolve, 100));
  }

  ws = new WebSocket(`ws://127.0.0.1:${port}/ws`);
  const events = [];
  const waiters = [];
  ws.addEventListener('message', ({ data }) => {
    const event = JSON.parse(data);
    events.push(event);
    for (const waiter of [...waiters]) {
      if (waiter.predicate(event)) {
        clearTimeout(waiter.timer);
        waiters.splice(waiters.indexOf(waiter), 1);
        waiter.resolve(event);
      }
    }
  });
  await new Promise((resolve, reject) => {
    ws.addEventListener('open', resolve, { once: true });
    ws.addEventListener('error', reject, { once: true });
  });
  const waitFor = (predicate, label) => {
    const existing = events.find(predicate);
    if (existing) return Promise.resolve(existing);
    return new Promise((resolve, reject) => {
      const waiter = { predicate, resolve, timer: null };
      waiter.timer = setTimeout(() => {
        waiters.splice(waiters.indexOf(waiter), 1);
        reject(new Error(`timed out waiting for ${label}`));
      }, 8000);
      waiters.push(waiter);
    });
  };
  let nextRequest = 1;
  const request = (type, fields = {}) => {
    const reqId = `test-${nextRequest++}`;
    ws.send(JSON.stringify({ type, reqId, ...fields }));
    return waitFor((event) => event.reqId === reqId, type);
  };

  const hello = await waitFor((event) => event.type === 'bridge:hello', 'hello');
  assert.equal(hello.kimiAvailable, true);
  assert.equal(hello.kimiError, null);

  const created = await request('session:new', { backend: 'kimi', cwd: home, mode: 'auto' });
  assert.equal(created.type, 'session:created');
  assert.match(created.session.id, /^kimi-/);
  assert.equal(created.session.kimiAcpSessionId, 'native-kimi-1');
  const asked = (method) => fs.readFileSync(requests, 'utf8').trim().split('\n').map(JSON.parse).filter((msg) => msg.method === method).map((msg) => msg.params);
  // K3.2 Flash is the default, also for an app that still asks for a model Kimi no longer has.
  assert.equal(created.session.model, 'kimi-code/k3.2-flash');
  assert.deepEqual(created.session.availableModels.map((m) => m.id), ['kimi-code/k3.1-pro', 'kimi-code/k3.2-flash', 'kimi-code/k2']);
  assert.equal(asked('session/set_model').at(-1).modelId, 'kimi-code/k3.2-flash');
  assert.equal(asked('session/set_config_option').at(-1).value, 'high');
  const listed = await waitFor((event) => event.type === 'models:list' && event.backend === 'kimi', 'Kimi models');
  assert.equal(listed.models[0].name, 'K3.2 Flash');
  const old = await request('session:new', { backend: 'kimi', cwd: home, model: 'kimi-k2.5', effort: 'max' });
  assert.equal(old.session.model, 'kimi-code/k3.2-flash');
  assert.equal(asked('session/set_config_option').at(-1).value, 'max');
  const pro = await request('session:new', { backend: 'kimi', cwd: home, model: 'kimi-k3.1-pro' });
  assert.equal(pro.session.model, 'kimi-code/k3.1-pro');
  await request('session:set_effort', { sessionId: created.session.id, effort: 'low' });
  assert.deepEqual(asked('session/set_config_option').at(-1), { sessionId: 'native-kimi-1', configId: 'thinking', value: 'low' });
  assert.ok(!JSON.stringify(events).includes('sk-private') && !output.includes('sk-private'), 'a key left the bridge');

  const model = await request('session:set_model', { sessionId: created.session.id, modelId: 'kimi-test-custom', backend: 'kimi' });
  assert.equal(model.type, 'session:model_updated');
  const mode = await request('session:set_mode', { sessionId: created.session.id, modeId: 'manual', backend: 'kimi' });
  assert.equal(mode.type, 'session:mode_updated');
  for (const [asked, sent] of [['yolo', 'yolo'], ['auto', 'auto'], ['plan', 'plan'], ['accept-edits', 'default']]) {
    await request('session:set_mode', { sessionId: created.session.id, modeId: asked, backend: 'kimi' });
    const calls = fs.readFileSync(requests, 'utf8').trim().split('\n').map(JSON.parse).filter((msg) => msg.method === 'session/set_mode');
    assert.equal(calls.at(-1).params.modeId, sent, `Kimi mode ${asked}`);
  }

  const prompt = request('session:prompt', { sessionId: created.session.id, text: 'Say hello', backend: 'kimi' });
  const permission = await waitFor((event) => event.type === 'acp:permission_request', 'Kimi permission');
  assert.equal(permission.permission.sessionId, created.session.id);
  assert.match(permission.permission.rpcId, /^kimi:/);
  const answered = await request('permission:respond', { rpcId: permission.permission.rpcId, optionId: 'allow' });
  assert.equal(answered.ok, true);
  const chunk = await waitFor((event) => event.type === 'acp:update' && event.update?.content?.text === 'Kimi reply', 'Kimi reply');
  assert.equal(chunk.sessionId, created.session.id);
  assert.equal((await prompt).result.stopReason, 'end_turn');

  const usage = await request('usage:refresh');
  assert.equal(usage.limits.kimi.quotaWindow, 'monthly');
  assert.equal(usage.limits.kimi.pct5h, null);
  assert.equal(usage.limits.kimi.pct7d, null);

  const logged = fs.readFileSync(requests, 'utf8').trim().split('\n').map(JSON.parse);
  assert.ok(logged.some((msg) => msg.method === 'session/set_model' && msg.params.sessionId === 'native-kimi-1' && msg.params.modelId === 'kimi-test-custom'));
  assert.ok(logged.some((msg) => msg.id === 'permission-1' && msg.result?.outcome?.optionId === 'allow'));

  const source = fs.readFileSync(path.join(root, 'bridge', 'server.mjs'), 'utf8');
  assert.match(source, /backend === 'kimi' \? config\.kimiBin/);
  assert.match(source, /rawBackend === 'kimi' \? 'kimi'/);
  // Every installer must reach the phone: bundled in the APK, copied by setup, accepted on update
  const gradle = fs.readFileSync(path.join(root, 'android', 'app', 'build.gradle.kts'), 'utf8');
  const setup = fs.readFileSync(path.join(root, 'bridge', 'termux-setup.sh'), 'utf8');
  for (const name of fs.readdirSync(path.join(root, 'bridge')).filter((f) => /^install-.*\.sh$/.test(f))) {
    assert.ok(gradle.includes(`"${name}"`), `${name} is not bundled in the APK`);
    assert.ok(setup.includes(name), `${name} is not copied by termux-setup.sh`);
    assert.ok(source.includes(`'${name}'`), `${name} is not accepted by bridge:update_files`);
  }
  console.log('ok   Kimi availability and ACP session creation');
  console.log('ok   K3.2 Flash by default, models and thinking levels');
  console.log('ok   ACP model/mode requests, permission response, and streaming prompt');
  console.log('ok   monthly quota with null (not invented) percentages');
  console.log('ok   Kimi TUI routing and installer presence');
  console.log('all Kimi bridge tests passed');
} catch (error) {
  console.error(error.stack || error);
  console.error(output);
  process.exitCode = 1;
} finally {
  try { ws?.close(); } catch {}
  if (server) {
    server.kill('SIGTERM');
    await new Promise((resolve) => {
      const timer = setTimeout(resolve, 2000);
      server.once('exit', () => { clearTimeout(timer); resolve(); });
    });
  }
  fs.rmSync(home, { recursive: true, force: true });
}
