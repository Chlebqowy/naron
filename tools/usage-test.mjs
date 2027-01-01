// Test bridge usage estimation, Claude/Codex N/A handling, persistence, and agy calibration
// against an isolated temp HOME.
//   node tools/usage-test.mjs
import { usageLines } from '../bridge/telemetry.mjs';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';

const here = path.dirname(fileURLToPath(import.meta.url));
const src = fs.readFileSync(path.join(here, '..', 'bridge', 'server.mjs'), 'utf8');
const startMarker = 'const AGY_DEFAULT_CAP_5H';
const endMarker = '// Run a shell command or agy CLI subcommand';
const a = src.indexOf(startMarker);
const b = src.indexOf(endMarker);
assert.ok(a > 0 && b > a, 'usage section markers not found');
const body = src.slice(a, b);
const AsyncFunction = Object.getPrototypeOf(async function () {}).constructor;

async function instantiate(homeDir) {
  const fakeOs = { ...os, homedir: () => homeDir };
  const fakeAcp = { broadcast: () => {} };
  const bridgeLog = () => {};
  // The bridge's state paths (`migrateStorage`), kept inside the temp HOME.
  const storage = { files: { 'usage-limits.json': path.join(homeDir, 'state', 'usage-limits.json') } };
  // Never run the real `agy usage`: the estimates under test come from the seeded transcripts.
  const agyAvailable = false;
  const config = {};
  const agentEnv = () => ({});
  return new AsyncFunction(
    'usageLines', 'fs', 'path', 'os', 'acp', 'bridgeLog', 'storage', 'agyAvailable', 'config', 'agentEnv',
    `${body}\nreturn {
      modelQuotaWeight, weightedTokens, estimateTextTokens, inferContextWindow,
      scanClaudeTranscripts, scanAgyTranscripts, agySessionUsage,
      noteRateWindow, noteClaudeRateLimit, noteLimitError, scanUsageLimits,
      limitsNeedsFastRefresh, rateWindows, limitState, calibratedCaps, USAGE_STATE_PATH
    };`,
  )(usageLines, fs, path, fakeOs, fakeAcp, bridgeLog, storage, agyAvailable, config, agentEnv);
}

const home = fs.mkdtempSync(path.join(os.tmpdir(), 'naron-usage-'));
let failures = 0;
const step = async (name, fn) => {
  try { await fn(); console.log(`ok   ${name}`); }
  catch (e) { failures++; console.log(`FAIL ${name}\n     ${e.stack || e.message}`); }
};

try {
  // Seed realistic Claude + Agy transcripts in the temp HOME.
  const now = Date.now();
  const recentIso = new Date(now - 20 * 60 * 1000).toISOString();
  const claudeDir = path.join(home, '.claude', 'projects', 'demo');
  fs.mkdirSync(claudeDir, { recursive: true });
  const claudeLines = [
    // Streaming partial chunk followed by final chunk with same message.id
    JSON.stringify({
      timestamp: recentIso,
      message: { id: 'msg_1', model: 'claude-sonnet-5-5', usage: { input_tokens: 100, output_tokens: 2, cache_creation_input_tokens: 0, cache_read_input_tokens: 1000 } },
    }),
    JSON.stringify({
      timestamp: recentIso,
      message: { id: 'msg_1', model: 'claude-sonnet-5-5', usage: { input_tokens: 100, output_tokens: 400, cache_creation_input_tokens: 0, cache_read_input_tokens: 1000 } },
    }),
    // Synthetic message should be ignored
    JSON.stringify({
      timestamp: recentIso,
      message: { id: 'msg_syn', model: '<synthetic>', usage: { input_tokens: 999999, output_tokens: 999999 } },
    }),
  ];
  fs.writeFileSync(path.join(claudeDir, 'session.jsonl'), claudeLines.join('\n') + '\n');

  const agyLogDir = path.join(home, '.gemini', 'antigravity-cli', 'brain', 'sess-1', '.system_generated', 'logs');
  fs.mkdirSync(agyLogDir, { recursive: true });
  const agyLines = [
    JSON.stringify({
      step_index: 1,
      type: 'PLANNER_RESPONSE',
      created_at: recentIso,
      model: 'gemini-4-neon-high',
      input_tokens: 500_000,
      output_tokens: 100_000,
      cache_read_tokens: 2_000_000,
    }),
    JSON.stringify({
      step_index: 2,
      type: 'PLANNER_RESPONSE',
      created_at: recentIso,
      model: 'gemini-4-hydrogen-low',
      input_tokens: 200_000,
      output_tokens: 20_000,
      cache_read_tokens: 500_000,
    }),
  ];
  fs.writeFileSync(path.join(agyLogDir, 'transcript.jsonl'), agyLines.join('\n') + '\n');

  const u = await instantiate(home);

  await step('weightedTokens weights output 5x and scales by model tier', async () => {
    assert.equal(u.weightedTokens({ input: 100, output: 100, cacheCreate: 0, cacheRead: 1000, model: 'claude-sonnet-5-5' }), 700);
    assert.equal(u.weightedTokens({ input: 100, output: 100, cacheCreate: 0, cacheRead: 1000, model: 'claude-opus-5-5' }), 2450);
    assert.equal(u.weightedTokens({ input: 100, output: 100, cacheCreate: 0, cacheRead: 1000, model: 'claude-haiku-5-5' }), 245);
    assert.ok(u.estimateTextTokens('hello world') >= 2);
  });

  await step('scanClaudeTranscripts takes final chunk per message.id and skips synthetic', async () => {
    const res = u.scanClaudeTranscripts(now - 5 * 3600 * 1000, now - 7 * 86400 * 1000);
    // 100 + 400*5 + 1000*0.1 = 2200
    assert.equal(res.tokens5h, 2200);
    assert.equal(res.tokens7d, 2200);
  });

  await step('Claude & Codex return null (N/A) without exact readings while agy estimates', async () => {
    const snap = await u.scanUsageLimits();
    assert.equal(snap.claude.pct5h, null);
    assert.equal(snap.claude.pct7d, null);
    assert.equal(snap.claude.exact, false);
    assert.equal(snap.claude.exact5h, false);
    assert.equal(snap.claude.exact7d, false);
    assert.equal(snap.claude.tokens5h, 2200);
    assert.equal(snap.codex.pct5h, null);
    assert.equal(snap.codex.pct7d, null);
    assert.ok(snap.agy.pct5h > 0 && snap.agy.pct5h < 1, `agy pct5h=${snap.agy.pct5h}`);
    assert.equal(snap.agy.exact, false);
    assert.equal(u.limitsNeedsFastRefresh(snap), true);
  });

  await step('Claude partial exact rate_limit_event sets only reported window and keeps other null', async () => {
    const futureSec = Math.floor((now + 2 * 3600 * 1000) / 1000);
    u.noteClaudeRateLimit({ rateLimitType: 'five_hour', utilization: 0.42, resetsAt: futureSec, status: 'allowed' });
    const snap = await u.scanUsageLimits();
    assert.equal(snap.claude.pct5h, 0.42);
    assert.equal(snap.claude.exact5h, true);
    assert.equal(snap.claude.pct7d, null);
    assert.equal(snap.claude.exact7d, false);
    assert.equal(snap.claude.exact, true);
    // New window without utilization clears stale pct while updating resetsAt
    u.noteClaudeRateLimit({ rateLimitType: 'five_hour', resetsAt: futureSec + 5 * 3600, status: 'allowed' });
    const snap2 = await u.scanUsageLimits();
    assert.equal(snap2.claude.pct5h, null);
    assert.equal(snap2.claude.exact5h, false);
    assert.equal(snap2.claude.resets5hAt, (futureSec + 5 * 3600) * 1000);
  });

  await step('agy auto-calibrates on limit error and persists state across restarts', async () => {
    const futureSec = Math.floor((now + 3 * 3600 * 1000) / 1000);
    u.noteClaudeRateLimit({ rateLimitType: 'five_hour', utilization: 0.61, resetsAt: futureSec, status: 'allowed' });
    assert.equal(u.noteLimitError('agy', 'Quota exceeded, resets in 2 hours'), true);
    assert.ok(u.calibratedCaps.agy.cap5h >= 500_000, `calibrated cap5h=${u.calibratedCaps.agy.cap5h}`);
    // Wait for debounced save (250ms)
    await new Promise((r) => setTimeout(r, 400));
    assert.ok(fs.existsSync(u.USAGE_STATE_PATH), 'usage-limits.json written');

    // Fresh instance simulates bridge restart
    const u2 = await instantiate(home);
    const snap = await u2.scanUsageLimits();
    assert.equal(snap.claude.pct5h, 0.61, 'persisted exact claude 5h window survives restart');
    assert.equal(snap.claude.exact5h, true);
    assert.equal(snap.agy.calibrated, true, 'calibrated agy cap survives restart');
    assert.equal(snap.agy.limitHit, true);
  });

  await step('bounded scans preserve UTF-8 across blocks, skip huge rows and tolerate a final partial row', async () => {
    const file = path.join(home, 'lines');
    const rows = ['a'.repeat(65535) + '🍞', 'next', 'x'.repeat(4 * 1024 * 1024 + 1), 'last'];
    fs.writeFileSync(file, rows.join('\n'));
    const expected = [rows[0], rows[1], rows[3]];
    assert.deepEqual([...usageLines(file)], expected);
    assert.deepEqual([...usageLines(file, true)], expected.reverse());
    fs.writeFileSync(file, '');
    assert.deepEqual([...usageLines(file, true)], []);
  });

  await step('Codex refresh notices appends and truncation and uses the newest valid reading', async () => {
    const dir = path.join(home, '.codex', 'sessions');
    fs.mkdirSync(dir, { recursive: true });
    const file = path.join(dir, 'test.jsonl');
    const row = pct => JSON.stringify({ rate_limits: { primary: { window_minutes: 300, used_percent: pct } } });
    fs.writeFileSync(file, row(12) + '\n');
    assert.equal((await u.scanUsageLimits()).codex.pct5h, 0.12);
    fs.appendFileSync(file, row(42) + '\n{"rate_limits":');
    assert.equal((await u.scanUsageLimits()).codex.pct5h, 0.42);
    fs.writeFileSync(file, row(7));
    assert.equal((await u.scanUsageLimits()).codex.pct5h, 0.07);
  });

  await step('agySessionUsage computes contextTokens and contextWindow', async () => {
    const su = u.agySessionUsage('sess-1');
    assert.ok(su);
    assert.equal(su.turns, 2);
    assert.equal(su.contextTokens, 700_000);
    assert.equal(su.contextWindow, 1_000_000);
  });
} finally {
  fs.rmSync(home, { recursive: true, force: true });
}

if (failures > 0) process.exit(1);
console.log('all usage tests passed');
