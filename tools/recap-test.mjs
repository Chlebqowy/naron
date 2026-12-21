// Tests bridge/recap.mjs: Codex sessions are counted the way Codex's own recap counts them, and the
// bridge ships it and answers `bridge:recap`.
//   node tools/recap-test.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import zlib from 'node:zlib';
import { fileURLToPath } from 'node:url';
import { recapStats } from '../bridge/recap.mjs';

const home = fs.mkdtempSync(path.join(os.tmpdir(), 'naron-recap-'));
const codex = path.join(home, '.codex');
const now = Date.parse('2026-12-22T12:00:00Z');
const jwt = (claims) => `x.${Buffer.from(JSON.stringify(claims)).toString('base64url')}.x`;

/** One session file; `records` are `[type, payload, time?]`. */
function session(id, day, records, { meta = {}, dir = 'sessions/2026', zst = false } = {}) {
  const at = `${day}T12:00:00.000Z`;
  const lines = [['session_meta', { id, source: 'cli', thread_source: 'user', ...meta }], ...records]
    .map(([type, payload, time = at], ordinal) => JSON.stringify({ timestamp: time, ordinal, type, payload })).join('\n');
  fs.mkdirSync(path.join(codex, dir), { recursive: true });
  const file = path.join(codex, dir, `rollout-${day}T12-00-00-${id}.jsonl`);
  if (zst) fs.writeFileSync(`${file}.zst`, zlib.zstdCompressSync(lines));
  else fs.writeFileSync(file, lines);
}
const turn = (id, model) => ['turn_context', { turn_id: id, model }];
const item = (value, turnId = 't') => ['event_msg', { type: 'item_completed', turn_id: turnId, item: value }];
const prompt = (id, turnId, text = 'hello') => item({ type: 'UserMessage', id, content: [{ type: 'text', text }] }, turnId);
const used = (total, extra = {}) => ['event_msg', { type: 'token_count', info: { total_token_usage: { input_tokens: 1, output_tokens: 1, total_tokens: total, ...extra }, model_context_window: 900 } }];

try {
  assert.equal(await recapStats(2026, { env: {}, home, now }), null, 'no sessions');
  fs.mkdirSync(codex);
  fs.writeFileSync(path.join(codex, 'auth.json'), JSON.stringify({ tokens: { account_id: 'acc', id_token: jwt({ 'https://api.openai.com/auth': { chatgpt_user_id: 'me' } }) } }));

  session('a', '2026-03-02', [
    turn('t1', 'model-a'), prompt('p1', 't1'), prompt('p1', 't1'), prompt('empty', 't1', '  '), prompt('p2', 't1'),
    ['response_item', { type: 'function_call', call_id: 'c1' }],
    item({ type: 'CommandExecution', id: 'c1' }), item({ type: 'CommandExecution', id: 'shell', source: 'userShell' }),
    item({ type: 'Extension', kind: 'web.search', id: 'w1' }), item({ type: 'Extension', kind: 'clock.sleep', id: 's1' }),
    item({ type: 'Extension', kind: 'image_gen.generation', id: 'i1', status: 'completed', failure: null }),
    item({ type: 'Extension', kind: 'image_gen.generation', id: 'i2', status: 'failed' }),
    item({ type: 'SubAgentActivity', kind: 'started', agent_thread_id: 'sub' }), item({ type: 'SubAgentActivity', kind: 'completed', agent_thread_id: 'sub' }),
    ['event_msg', { type: 'thread_goal_updated', goal: { status: 'complete', created_at: 5, time_used_seconds: 3700 } }],
    used(100), used(100), used(250), used(900, { input_tokens: 0, output_tokens: 0 }), used(1000),
  ]);
  // Another day of the same conversation, after a revert: only its own responses count.
  session('a', '2026-03-03', [
    turn('t2', 'model-b'), prompt('p3', 't2'), used(5000), ['token_usage_record', { usage: { total_tokens: 40 } }],
  ], { meta: { history_base: { x: 1 } } });
  session('b', '2026-03-04', [
    ['event_msg', { type: 'task_started', turn_id: 't9' }], ['turn_context', { model: 'model-a' }], ['event_msg', { type: 'user_message', message: 'old style' }],
    prompt('future', 't9'), ['event_msg', { type: 'user_message', message: 'last year' }, '2025-12-30T12:00:00Z'],
  ], { dir: 'archived_sessions' });
  session('c', '2026-05-06', [prompt('p4', 'none')], { zst: Boolean(zlib.zstdCompressSync) });
  // Not the user's own, or another account's.
  session('d', '2026-05-07', [prompt('x', 't')], { meta: { source: 'exec' } });
  session('e', '2026-05-07', [prompt('x', 't')], { meta: { parent_thread_id: 'a' } });
  session('f', '2026-05-07', [prompt('x', 't')], { meta: { account_scoped: true, creator_user_id: 'someone', creator_account_id: 'acc' } });
  session('g', '2026-05-07', [], { meta: { account_scoped: true, creator_user_id: 'me', creator_account_id: 'acc' } });
  fs.writeFileSync(path.join(codex, 'sessions', '2026', 'rollout-2026-05-08T00-00-00-broken.jsonl'), '{"type":"session_meta"\nnot json\n');

  const stats = await recapStats(2026, { env: {}, home, now });
  assert.deepEqual(stats, {
    year: 2026, goals: 1, longestGoal: 3700, images: 1, agents: 1, tools: 4, tokens: 390, prompts: 6, conversations: 3, days: 4, streak: 3,
    weekdays: [2, 1, 3, 0, 0, 0, 0], longestDays: 2, longestPrompts: 3,
    models: [{ name: 'model-a', prompts: 4 }, { name: 'model-b', prompts: 1 }],
  });
  assert.equal(await recapStats(2025, { env: {}, home, now }), null, 'one prompt is no year');
  assert.deepEqual(await recapStats(2026, { env: { CODEX_HOME: codex }, home: '/nowhere', now }), stats);

  const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
  const read = (...parts) => fs.readFileSync(path.join(root, ...parts), 'utf8');
  assert.ok(read('android', 'app', 'build.gradle.kts').includes('src.resolve("recap.mjs")'));
  assert.ok(read('bridge', 'termux-setup.sh').includes(' recap.mjs '));
  assert.ok(read('bridge', 'server.mjs').includes("'recap.mjs',"));
  console.log('recap-test: ok');
} finally {
  fs.rmSync(home, { recursive: true, force: true });
}
