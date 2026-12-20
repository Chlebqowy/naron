// Tests images in the chat: the helpers in bridge/images.mjs, then a real bridge with fake Codex, Claude
// and Kimi CLIs: upload and read, native image input per agent, and generated images in the reply.
//   node tools/images-test.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import net from 'node:net';
import os from 'node:os';
import path from 'node:path';
import { spawn } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';
import {
  imageMarkdown, imageMime, imageNotShown, imagePrompt, imageRead, imageResolvePath, imageSave, imageStripData, imageStripMarkdown,
} from '../bridge/images.mjs';

if (process.platform === 'win32') {
  console.log('skipped: the fake CLIs need a POSIX shell');
  process.exit(0);
}
const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'naron-images-'));
const PNG = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==', 'base64');
const png = (tail) => Buffer.concat([PNG, Buffer.from(tail)]); // same image, different bytes
const log = path.join(home, 'calls.jsonl');
const calls = () => fs.readFileSync(log, 'utf8').trim().split('\n').map(JSON.parse);
let server;
let ws;
let ollama;
let output = '';

function helpers() {
  const dir = path.join(home, 'helpers');
  const a = imageSave(dir, PNG, '../My photo (1).heic');
  assert.match(path.basename(a), /^My-photo-1-[0-9a-f]{8}\.png$/);
  assert.equal(path.dirname(a), dir);
  assert.throws(() => imageSave(dir, Buffer.from('<svg xmlns="http://www.w3.org/2000/svg"/>')), /Not a PNG/);
  assert.equal(imageMime(Buffer.from('short')), null);
  assert.throws(() => imageRead(path.join(dir, 'none.png')), /not found/);
  assert.throws(() => imageRead(dir), /Not an image file/);

  const spaced = path.join(dir, 'with space.png');
  fs.writeFileSync(spaced, png('x'));
  assert.equal(imageMarkdown('a [b]', spaced), `![a  b](<${spaced}>)`);
  assert.equal(imageResolvePath('with%20space.png', dir), spaced);
  assert.equal(imageResolvePath(pathToFileURL(spaced).href), spaced);
  assert.equal(imageResolvePath('https://example.com/x.png', dir), '');

  const text = `Compare\n\n${imageMarkdown('one', a)} and ${imageMarkdown('two', spaced)}\n![rel](docs/x.png) ![gone](/gone.png) ![web](https://e.com/x.png)`;
  const prompt = imagePrompt(text);
  assert.equal(prompt.text, `Compare\n\n[Attached image: ${a}] and [Attached image: ${spaced}]\n![rel](docs/x.png) ![gone](/gone.png) ![web](https://e.com/x.png)`);
  assert.deepEqual(prompt.images.map((i) => [i.path, i.mime]), [[a, 'image/png'], [spaced, 'image/png']]);
  const big = path.join(dir, 'big.png');
  fs.writeFileSync(big, Buffer.concat([PNG, Buffer.alloc(4_000_000)]));
  assert.deepEqual(imagePrompt(imageMarkdown('', big)), { text: `[Attached image: ${big}]`, images: [] });
  assert.equal(imageStripMarkdown(imageMarkdown('x', a)), '');

  const copy = path.join(dir, 'copy.png');
  fs.copyFileSync(a, copy);
  assert.deepEqual(imageNotShown([a, spaced], '![c](copy.png)', dir), [spaced]);
  assert.deepEqual(imageStripData([{ type: 'image', source: { data: 'AAAA' } }, { type: 'text', text: 'ok' }]), [{ type: 'text', text: '[image]' }, { type: 'text', text: 'ok' }]);
  assert.equal(imageStripData('plain'), 'plain');
  console.log('ok   image helpers');
}

function fakeCli(name, body) {
  const script = path.join(home, `${name}.mjs`);
  fs.writeFileSync(script, `import fs from 'node:fs';\nimport path from 'node:path';
const args = process.argv.slice(2);
const log = (value) => fs.appendFileSync(${JSON.stringify(log)}, JSON.stringify({ cli: ${JSON.stringify(name)}, ...value }) + '\\n');
const send = (value) => process.stdout.write(JSON.stringify(value) + '\\n');
const lines = (handle) => { let buf = ''; process.stdin.setEncoding('utf8'); process.stdin.on('data', (c) => { buf += c; let at; while ((at = buf.indexOf('\\n')) >= 0) { const l = buf.slice(0, at).trim(); buf = buf.slice(at + 1); if (l) handle(JSON.parse(l)); } }); };
if (args.includes('--version')) { console.log('9.9.9'); process.exit(0); }
${body}`);
  const bin = path.join(home, name);
  fs.writeFileSync(bin, `#!/bin/sh\nexec "${process.execPath}" "${script}" "$@"\n`, { mode: 0o755 });
  return bin;
}

const codexBin = fakeCli('codex', `
if (args[0] === 'login') { console.log('Logged in'); process.exit(0); }
if (args[0] === 'debug') { console.log(JSON.stringify({ models: [{ slug: 'sees', visibility: 'list', input_modalities: ['text', 'image'] }, { slug: 'blind', visibility: 'list', input_modalities: ['text'] }] })); process.exit(0); }
log({ args });
const dir = path.join(process.env.HOME, '.codex', 'generated_images', 'thread-1');
fs.mkdirSync(dir, { recursive: true });
const n = fs.readdirSync(dir).length;
const png = Buffer.from(${JSON.stringify(PNG.toString('base64'))}, 'base64');
send({ type: 'thread.started', thread_id: 'thread-1' });
fs.writeFileSync(path.join(dir, 'exec-' + n + 'a.png'), Buffer.concat([png, Buffer.from('a' + n)]));
fs.writeFileSync(path.join(dir, 'exec-' + n + 'b.png'), Buffer.concat([png, Buffer.from('b' + n)]));
send({ type: 'item.completed', item: { id: 'i', type: 'agent_message', text: 'Here: ![mine](' + path.join(dir, 'exec-' + n + 'b.png') + ')' } });
send({ type: 'turn.completed', usage: { input_tokens: 1, output_tokens: 1 } });`);

const claudeBin = fakeCli('claude', `
if (args.includes('--help')) { console.log('--append-system-prompt --permission-prompt-tool'); process.exit(0); }
if (args[0] === 'auth') { console.log('{"loggedIn":true}'); process.exit(0); }
lines((msg) => {
  if (msg.type === 'control_request') { send({ type: 'control_response', response: { subtype: 'success', request_id: msg.request_id, response: {} } }); return; }
  if (msg.type !== 'user') return;
  log({ content: msg.message.content });
  send({ type: 'user', message: { content: [{ type: 'tool_result', tool_use_id: 't', content: [{ type: 'image', source: { data: 'QUJD' } }] }] } });
  send({ type: 'assistant', message: { content: [{ type: 'text', text: 'seen' }] } });
  send({ type: 'result', subtype: 'success', result: 'seen' });
});`);

const kimiBin = fakeCli('kimi', `
lines((msg) => {
  const ok = (result) => send({ jsonrpc: '2.0', id: msg.id, result });
  if (msg.method === 'initialize') ok({ agentInfo: { name: 'Kimi' }, agentCapabilities: { promptCapabilities: { image: true } } });
  else if (msg.method === 'session/new') ok({ sessionId: 'k1', modes: { currentModeId: 'default' } });
  else if (msg.method === 'session/prompt') {
    log({ prompt: msg.params.prompt });
    const update = (content) => send({ jsonrpc: '2.0', method: 'session/update', params: { sessionId: 'k1', update: { sessionUpdate: 'agent_message_chunk', content } } });
    update({ type: 'text', text: 'Look:' });
    update({ type: 'image', mimeType: 'image/png', data: ${JSON.stringify(PNG.toString('base64'))} });
    ok({ stopReason: 'end_turn' });
  } else if (msg.id !== undefined) ok({});
});`);

const freePort = () => new Promise((resolve) => {
  const l = net.createServer();
  l.listen(0, '127.0.0.1', () => { const { port } = l.address(); l.close(() => resolve(port)); });
});

try {
  helpers();

  const ollamaCalls = [];
  ollama = http.createServer((req, res) => {
    let body = '';
    req.on('data', (c) => { body += c; });
    req.on('end', () => {
      const json = body ? JSON.parse(body) : {};
      if (req.url === '/api/tags') res.end(JSON.stringify({ models: [{ name: 'eyes' }, { name: 'plain' }] }));
      else if (req.url === '/api/show') res.end(JSON.stringify({ capabilities: json.model === 'eyes' ? ['completion', 'vision'] : ['completion'] }));
      else { ollamaCalls.push(json); res.end(`${JSON.stringify({ message: { content: 'ok' }, done: true })}\n`); }
    });
  });
  await new Promise((resolve) => { ollama.listen(0, '127.0.0.1', resolve); });

  const port = await freePort();
  const env = { ...process.env };
  for (const key of ['CODEX_HOME', 'CLAUDE_CONFIG_DIR', 'PREFIX', 'TERMUX_VERSION']) delete env[key];
  server = spawn(process.execPath, [path.join(root, 'bridge', 'server.mjs'), '--host', '127.0.0.1', '--port', String(port), '--workspace', home], {
    cwd: path.join(root, 'bridge'),
    env: {
      ...env,
      HOME: home,
      XDG_CONFIG_HOME: path.join(home, '.config'),
      XDG_DATA_HOME: path.join(home, '.local', 'share'),
      XDG_STATE_HOME: path.join(home, '.local', 'state'),
      AGY_BIN: path.join(home, 'missing-agy'),
      KIMI_BIN: kimiBin,
      CLAUDE_BIN: claudeBin,
      CODEX_BIN: codexBin,
      OLLAMA_URL: `http://127.0.0.1:${ollama.address().port}`,
    },
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  server.stdout.on('data', (c) => { output += c; });
  server.stderr.on('data', (c) => { output += c; });
  for (let i = 0; ; i++) {
    try { if ((await fetch(`http://127.0.0.1:${port}/health`)).ok) break; } catch {}
    if (i === 100) throw new Error('bridge did not start');
    await new Promise((r) => setTimeout(r, 100));
  }

  ws = new WebSocket(`ws://127.0.0.1:${port}/ws`);
  const events = [];
  const waiters = new Set();
  ws.addEventListener('message', ({ data }) => { events.push(JSON.parse(data)); for (const check of [...waiters]) check(); });
  const waitFor = (find, label) => new Promise((resolve, reject) => {
    const timer = setTimeout(() => { waiters.delete(check); reject(new Error(`timed out waiting for ${label}`)); }, 10_000);
    const check = () => { const hit = events.find(find); if (hit) { clearTimeout(timer); waiters.delete(check); resolve(hit); } };
    waiters.add(check);
    check();
  });
  await new Promise((resolve, reject) => { ws.addEventListener('open', resolve); ws.addEventListener('error', reject); });
  let next = 1;
  const request = (type, fields = {}) => {
    const reqId = next++;
    ws.send(JSON.stringify({ type, reqId, ...fields }));
    return waitFor((e) => e.reqId === reqId, type);
  };
  const reply = (id) => events.filter((e) => e.type === 'acp:update' && e.sessionId === id && e.update.sessionUpdate === 'agent_message_chunk').map((e) => e.update.content.text).join('');
  const ask = async (backend, text, model, mode) => {
    const { session } = await request('session:new', { backend, cwd: home, model, mode });
    if (mode) assert.equal(session.mode, mode);
    const done = await request('session:prompt', { sessionId: session.id, text, backend, autoTitle: false });
    assert.equal(done.type, 'session:prompt_result', JSON.stringify(done));
    return session.id;
  };

  const hello = await waitFor((e) => e.type === 'bridge:hello', 'hello');
  assert.ok(hello.features.includes('images'));
  const up = await request('image:upload', { name: 'cat.jpg', contentBase64: PNG.toString('base64') });
  assert.match(up.path, /images\/uploads\/cat-[0-9a-f]{8}\.png$/);
  assert.match((await request('image:upload', { name: 'x', contentBase64: 'aGVsbG8gd29ybGQgaGVsbG8=' })).error, /Not a PNG/);
  const got = await request('image:read', { path: up.path });
  assert.equal(got.contentBase64, PNG.toString('base64'));
  assert.equal((await request('image:read', { path: up.path, mtimeMs: got.mtimeMs })).unchanged, true);
  assert.match((await request('image:read', { path: 'none.png', cwd: home })).error, /not found/);
  console.log('ok   upload and read');

  const text = `What is this?\n\n${imageMarkdown('cat', up.path)}`;
  const seen = `What is this?\n\n[Attached image: ${up.path}]`;
  const data = PNG.toString('base64');

  await waitFor((e) => e.type === 'models:list' && e.backend === 'codex', 'Codex catalog');
  let id = await ask('codex', text, 'sees', 'suggest');
  let args = calls().at(-1).args;
  assert.deepEqual(args.slice(0, 3), ['exec', '--sandbox', 'read-only']);
  assert.deepEqual(args.slice(-3, -1), [`--image=${up.path}`, '--']);
  assert.ok(args.at(-1).endsWith(seen));
  const dir = path.join(home, '.codex', 'generated_images', 'thread-1');
  assert.equal(reply(id).split('exec-0a.png').length, 2, 'the generated image is shown');
  assert.equal(reply(id).split('exec-0b.png').length, 2, 'one the reply shows itself is not repeated');
  await request('session:set_mode', { sessionId: id, modeId: 'auto-edit', backend: 'codex' });
  await request('session:prompt', { sessionId: id, text: 'again', backend: 'codex' });
  assert.deepEqual(calls().at(-1).args.slice(0, 5), ['exec', '--sandbox', 'workspace-write', 'resume', 'thread-1']);
  assert.equal(reply(id).split('exec-0a.png').length, 2, 'earlier images are not repeated');
  assert.ok(reply(id).includes(imageMarkdown('Generated image', path.join(dir, 'exec-2a.png'))));
  await ask('codex', text, 'blind');
  args = calls().at(-1).args;
  assert.ok(!args.some((a) => a.startsWith('--image')) && args.at(-1).endsWith(seen));
  console.log('ok   Codex image input and generated images');
  for (const [mode, expected] of [['read-only', 'suggest'], ['workspace-write', 'auto-edit'],
      ['danger-full-access', 'full-auto'], ['full-auto', 'full-auto'], ['unknown', 'suggest']]) {
    const { session } = await request('session:new', { backend: 'codex', cwd: home, mode });
    assert.equal(session.mode, expected);
    assert.equal(session.model, 'gpt-6.3-astra');
  }
  console.log('ok   Codex first turn, mode change on resume and legacy mode names');

  id = await ask('claude', text);
  const { content } = calls().at(-1);
  assert.deepEqual(content[0], { type: 'image', source: { type: 'base64', media_type: 'image/png', data } });
  assert.ok(content[1].text.endsWith(seen));
  assert.ok(!JSON.stringify(events.filter((e) => e.sessionId === id)).includes('QUJD'), 'no image data in tool output');
  await ask('claude', 'plain');
  assert.equal(typeof calls().at(-1).content, 'string');
  console.log('ok   Claude image input');

  id = await ask('kimi', text);
  const blocks = calls().at(-1).prompt;
  assert.ok(blocks[0].text.endsWith(seen));
  assert.deepEqual(blocks[1], { type: 'image', mimeType: 'image/png', data });
  const sent = reply(id).match(/^Look:\n\n!\[Generated image\]\((.+)\)/);
  assert.deepEqual(fs.readFileSync(sent[1]), PNG);
  console.log('ok   ACP image input and image replies');

  const local = await waitFor((e) => e.type === 'local:status', 'local models');
  assert.deepEqual(local.models.filter((m) => m.id !== 'coder').map((m) => m.images), [true, false]);
  await ask('local', text, 'eyes');
  assert.deepEqual(ollamaCalls.at(-1).messages.at(-1), { role: 'user', content: seen, images: [data] });
  await ask('local', text, 'plain');
  assert.deepEqual(ollamaCalls.at(-1).messages.at(-1), { role: 'user', content: seen });
  console.log('ok   local model image input');

  // The new file must reach the phone: in the APK's bundle, copied by setup, accepted on update
  const read = (...p) => fs.readFileSync(path.join(root, ...p), 'utf8');
  assert.ok(read('android', 'app', 'build.gradle.kts').includes('src.resolve("images.mjs")'));
  assert.ok(read('bridge', 'termux-setup.sh').includes(' images.mjs '));
  assert.ok(read('bridge', 'server.mjs').includes("'images.mjs',"));
  console.log('all image tests passed');
} catch (error) {
  console.error(error.stack || error);
  console.error(output.slice(-2000));
  process.exitCode = 1;
} finally {
  try { ws?.close(); } catch {}
  ollama?.close();
  if (server) {
    server.kill('SIGTERM');
    await new Promise((resolve) => { const t = setTimeout(resolve, 2000); server.once('exit', () => { clearTimeout(t); resolve(); }); });
  }
  fs.rmSync(home, { recursive: true, force: true });
}
