// Read-only prompts (`session:prompt.readOnly`): what the agents are started with and allowed to do.
//   node tools/read-only-test.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { readOnlyAllows, readOnlyRefusal } from '../bridge/read-only.mjs';

assert.ok(readOnlyAllows({ kind: 'fetch', name: 'https://example.com' }));
assert.ok(readOnlyAllows({ name: 'WebFetch' }) && readOnlyAllows({ kind: 'other', name: 'search_web' }));
for (const tool of [{ kind: 'edit', name: 'web_fetch' }, { kind: 'execute', name: 'curl https://example.com' }, { name: 'Bash' }, { name: 'mcp__web__fetch' }, { kind: 'read', name: 'a.txt' }, {}]) {
  assert.ok(!readOnlyAllows(tool), JSON.stringify(tool));
}
assert.deepEqual(readOnlyRefusal([{ optionId: 'y', kind: 'allow_once' }, { optionId: 'n', kind: 'reject_once' }]), { outcome: 'selected', optionId: 'n' });
assert.deepEqual(readOnlyRefusal([]), { outcome: 'cancelled' });

const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'naron-read-only-'));
const log = path.join(home, 'log.jsonl');
const logged = (what) => fs.readFileSync(log, 'utf8').trim().split('\n').map(JSON.parse).filter((l) => what in l).map((l) => l[what]);
const script = (name, body) => {
  const file = path.join(home, name);
  fs.writeFileSync(file, `#!${process.execPath}
const fs = require('node:fs');
const log = (v) => fs.appendFileSync(${JSON.stringify(log)}, JSON.stringify(v) + '\\n');
const send = (v) => process.stdout.write(JSON.stringify(v) + '\\n');
const args = process.argv.slice(2);
const lines = (run) => { let buf = ''; process.stdin.on('data', (d) => { buf += d; let at; while ((at = buf.indexOf('\\n')) >= 0) { const l = buf.slice(0, at); buf = buf.slice(at + 1); if (l.trim()) run(JSON.parse(l)); } }); };
if (args.includes('--version')) { console.log('2.1.999'); process.exit(0); }
if (args.includes('--help')) { console.log('Usage: --permission-prompts --replay-user-messages --append-system-prompt --tools --strict-mcp-config'); process.exit(0); }
${body}`, { mode: 0o755 });
  return file;
};

// Each prompt asks for a command, then for the web, and ends.
const claude = script('claude', `
if (!args.includes('-p')) process.exit(0);
log({ claude: args });
const ask = (id, tool_name) => send({ type: 'control_request', request_id: id, request: { subtype: 'can_use_tool', tool_name, input: {} } });
lines((m) => {
  if (m.type === 'user' && !m.uuid) { send({ type: 'system', subtype: 'init', session_id: 'c1' }); if (JSON.stringify(m).includes('SLOW')) return; ask('run', 'Bash'); }
  if (m.type === 'user' && m.uuid) log({ steered: true });
  const id = m.response?.request_id;
  if (id) log({ claudeAnswer: [id, m.response.response.behavior] });
  if (id === 'run') ask('web', 'WebFetch');
  if (id === 'web') send({ type: 'result', result: 'ok', usage: {} });
});`);
const agy = script('agy', `
if (args[0] !== 'acp') process.exit(0);
let prompt;
const ask = (id, kind) => send({ jsonrpc: '2.0', id, method: 'session/request_permission', params: { sessionId: 'a1', toolCall: { kind, title: kind }, options: [{ optionId: 'allow', kind: 'allow_once' }, { optionId: 'deny', kind: 'reject_once' }] } });
lines((m) => {
  if (m.method === 'session/set_mode') log({ mode: m.params.modeId });
  if (m.method === 'session/prompt') { prompt = m.id; log({ mode: 'prompt' }); return ask('run', 'execute'); }
  if (m.method) return m.id && send({ jsonrpc: '2.0', id: m.id, result: { sessionId: 'a1', modes: { currentModeId: 'default' } } });
  log({ agyAnswer: [m.id, m.result.outcome.optionId] });
  if (m.id === 'run') ask('web', 'fetch');
  if (m.id === 'web') send({ jsonrpc: '2.0', id: prompt, result: { stopReason: 'end_turn' } });
});`);

const port = await new Promise((resolve) => {
  const listener = net.createServer();
  listener.listen(0, '127.0.0.1', () => {
    const value = listener.address().port;
    listener.close(() => resolve(value));
  });
});
const server = spawn(process.execPath, [path.join(root, 'bridge', 'server.mjs'), '--host', '127.0.0.1', '--port', String(port), '--workspace', home], {
  cwd: path.join(root, 'bridge'),
  env: { ...process.env, HOME: home, XDG_CONFIG_HOME: path.join(home, 'config'), XDG_DATA_HOME: path.join(home, 'data'), XDG_STATE_HOME: path.join(home, 'state'), CLAUDE_BIN: claude, AGY_BIN: agy, CODEX_BIN: path.join(home, 'none'), KIMI_BIN: path.join(home, 'none') },
  stdio: ['ignore', 'pipe', 'pipe'],
});
let output = '';
server.stdout.on('data', (d) => { output += d; });
server.stderr.on('data', (d) => { output += d; });
let ws;
try {
  for (let at = 0; ; at += 1) {
    if (await fetch(`http://127.0.0.1:${port}/health`).then((r) => r.ok, () => false)) break;
    if (at === 100) throw new Error('bridge did not start');
    await new Promise((r) => setTimeout(r, 100));
  }
  ws = new WebSocket(`ws://127.0.0.1:${port}/ws`);
  const events = [];
  let next = 0;
  ws.addEventListener('message', ({ data }) => events.push(JSON.parse(data)));
  const wait = async (find, label) => {
    for (let at = 0; at < 400; at += 1) {
      const found = events.find(find);
      if (found) return found;
      await new Promise((r) => setTimeout(r, 25));
    }
    throw new Error(`timed out waiting for ${label}`);
  };
  const request = (type, fields) => {
    const reqId = `r${next += 1}`;
    ws.send(JSON.stringify({ type, reqId, ...fields }));
    return wait((e) => e.reqId === reqId, type);
  };
  const hello = await wait((e) => e.type === 'bridge:hello', 'hello');
  assert.ok(hello.features.includes('readOnly'));

  // Claude: an auto chat, read-only for one message, then as before in a new worker.
  const chat = (await request('session:new', { backend: 'claude', cwd: home, mode: 'auto' })).session;
  const say = (session, text, readOnly) => request('session:prompt', { sessionId: session.id, text, readOnly });
  assert.equal((await say(chat, 'one', true)).result.stopReason, 'end_turn');
  assert.deepEqual(logged('claudeAnswer'), [['run', 'deny'], ['web', 'allow']]);
  await say(chat, 'two');
  assert.deepEqual(logged('claudeAnswer').slice(2), [['run', 'allow'], ['web', 'allow']]);
  const [first, second] = logged('claude').filter((args) => args.includes('--include-partial-messages'));
  const mode = (args) => args[args.indexOf('--permission-mode') + 1];
  assert.ok(first.includes('--strict-mcp-config') && !/\b(Bash|Write|Edit)/.test(first[first.indexOf('--tools') + 1]) && mode(first) === 'default');
  assert.ok(!second.includes('--tools') && second.includes('--resume') && mode(second) !== 'plan');
  // During a turn that may do more, it waits instead of joining in, also in the saved file.
  say(chat, 'SLOW').catch(() => {}); // never answered
  await wait((e) => e.type === 'acp:prompt_started' && e.text === 'SLOW', 'the slow turn');
  say(chat, 'three', true).catch(() => {});
  await wait((e) => e.type === 'acp:queue' && e.queued.includes('three'), 'the queue');
  assert.equal(logged('steered').length, 0);
  const saved = fs.readdirSync(home, { recursive: true }).map(String).find((f) => f.endsWith('sessions.json'));
  const row = JSON.parse(fs.readFileSync(path.join(home, saved), 'utf8')).sessions.find((s) => s.id === chat.id);
  assert.deepEqual([row.queued, row.queuedReadOnly], [['three'], [true]]);

  // agy: plan mode before the prompt, and its own mode again before the next.
  const other = (await request('session:new', { backend: 'agy', cwd: home, mode: 'accept-edits' })).session;
  await say(other, 'one', true);
  assert.deepEqual(logged('mode').slice(-2), ['plan', 'prompt']);
  assert.deepEqual(logged('agyAnswer'), [['run', 'deny'], ['web', 'allow']]);
  await request('session:set_mode', { sessionId: other.id, modeId: 'auto', backend: 'agy' });
  await say(other, 'two');
  assert.deepEqual(logged('mode').slice(-2), ['default', 'prompt']);
  assert.deepEqual(logged('agyAnswer').slice(2), [['run', 'allow'], ['web', 'allow']]);

  const source = fs.readFileSync(path.join(root, 'bridge', 'server.mjs'), 'utf8');
  assert.ok(source.includes("'read-only.mjs',") && fs.readFileSync(path.join(root, 'bridge', 'termux-setup.sh'), 'utf8').includes('read-only.mjs'));
  console.log('read-only: ok');
} catch (err) {
  console.error(output.slice(-3000));
  throw err;
} finally {
  ws?.close();
  server.kill();
  fs.rmSync(home, { recursive: true, force: true });
}
