// Tests bridge/news.mjs: what it announces from the CLIs' own state, that the bridge ships it, and a
// real bridge with fake CLIs: `bridge:news` and the terminal that shows an announcement.
//   node tools/news-test.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import net from 'node:net';
import { spawn } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import { newsArgs, newsLetter, newsRecap, newsUpdate, newsLatest, newsVersionAtLeast, newsAgyNuxList, newsAgyNuxes } from '../bridge/news.mjs';

const home = fs.mkdtempSync(path.join(os.tmpdir(), 'naron-news-'));
const now = Date.parse('2026-12-22T12:00:00Z');
const at = (over = {}) => ({ env: {}, home, now, username: '', ...over });
const flag = {
  id: 'holiday-test', name: 'letter', from: '2026-12-21T11:15:00-08:00', until: '2027-01-03T16:00:00-08:00',
  pages: 'Dear {name|friend},\n\nThank you.\n\nThe team',
  details: ' \nMore usage.\n\n```\n{claude|╌╌ ✻ ╌╌}\n```\n\nP.S. **Stickers**.',
  footer: 'Terms: [example.com/t](https://example.com/t)   \n \n',
  link: { label: 'Claim your stickers' },
  ifHeld: { id: 'grant-1', words: { details: 'A reset: [example.com/r](https://example.com/r)' } },
};
const write = (state) => fs.writeFileSync(path.join(home, '.claude.json'), JSON.stringify(state));
let server;

async function realBridge() {
  write({ cachedGrowthBookFeatures: { tengu_x: { ...flag, from: '2020-01-01T00:00:00Z', until: '2099-01-01T00:00:00Z' } } });
  const fake = (name, version) => {
    const bin = path.join(home, name);
    fs.writeFileSync(bin, `#!/bin/sh\n[ "$1" = --version ] && { echo '${version}'; exit 0; }\necho "${name} ran with <$*>"\nsleep 5\n`, { mode: 0o755 });
    return bin;
  };
  const port = await new Promise((resolve) => {
    const probe = net.createServer().listen(0, '127.0.0.1', () => { const { port: p } = probe.address(); probe.close(() => resolve(p)); });
  });
  const env = { ...process.env };
  for (const key of ['CODEX_HOME', 'CLAUDE_CONFIG_DIR', 'PREFIX', 'TERMUX_VERSION']) delete env[key];
  const bridge = path.join(path.dirname(fileURLToPath(import.meta.url)), '..', 'bridge');
  server = spawn(process.execPath, [path.join(bridge, 'server.mjs'), '--host', '127.0.0.1', '--port', String(port), '--workspace', home], {
    cwd: bridge,
    env: {
      ...env,
      HOME: home,
      XDG_CONFIG_HOME: path.join(home, '.config'),
      XDG_DATA_HOME: path.join(home, '.local', 'share'),
      XDG_STATE_HOME: path.join(home, '.local', 'state'),
      NARON_NO_UPDATE_CHECK: '1',
      AGY_BIN: path.join(home, 'missing'),
      KIMI_BIN: path.join(home, 'missing'),
      CLAUDE_BIN: fake('claude', '2.1.354 (Claude Code)'),
      CODEX_BIN: fake('codex', 'codex-cli 0.1.0'),
    },
    stdio: 'ignore',
  });
  for (let i = 0; ; i += 1) {
    try { if ((await fetch(`http://127.0.0.1:${port}/health`)).ok) break; } catch {}
    if (i === 100) throw new Error('bridge did not start');
    await new Promise((r) => setTimeout(r, 100));
  }
  // Resolves with the first message `pick` returns something for; a refused socket gives its code.
  const listen = (url, pick) => new Promise((resolve, reject) => {
    const ws = new WebSocket(`ws://127.0.0.1:${port}${url}`);
    const timer = setTimeout(() => { ws.close(); reject(new Error(`nothing from ${url}`)); }, 10_000);
    const end = (value) => { clearTimeout(timer); ws.close(); resolve(value); };
    ws.addEventListener('message', ({ data }) => { const hit = pick(JSON.parse(data)); if (hit) end(hit); });
    ws.addEventListener('close', ({ code }) => end({ code }));
  });
  const news = await listen('/ws', (m) => m.type === 'bridge:news' && m.news.length && m.news);
  assert.deepEqual(news.map((n) => n.id), ['letter:holiday-test']);
  let screen = '';
  const shown = (m) => {
    if (m.type === 'tui:output') screen += Buffer.from(m.data, 'base64');
    return screen.includes('ran with') && screen;
  };
  assert.ok((await listen('/ws/tui?cmd=news&news=letter&backend=codex', shown)).includes('claude ran with </letter>'));
  assert.deepEqual(await listen('/ws/tui?cmd=news&news=recap', () => null), { code: 1008 });
}

try {
  // A newer CLI is announced once per version: the id carries it, so closing the card hides only that one.
  const update = newsUpdate('claude', '2.1.354 (Claude Code)', '2.1.360');
  assert.equal(update.id, 'update:claude:2.1.360');
  assert.equal(update.agent, 'claude');
  assert.match(update.body, /2\.1\.354/);
  assert.notEqual(newsUpdate('claude', '2.1.354', '2.2.0').id, update.id);
  assert.equal(newsUpdate('claude', '2.1.360', '2.1.360'), null);
  assert.equal(newsUpdate('codex', 'codex-cli 0.200.0', '0.199.9'), null);
  assert.equal(newsUpdate('codex', 'not a version', '0.199.9'), null);
  assert.equal(newsUpdate('agy', '1.0.0', '2.0.0'), null);
  // The registry is asked once for the three CLIs, a prerelease is not "latest", and the answer is kept.
  let asked = [];
  const registry = async (url) => { asked.push(url); return { version: url.includes('codex') ? '0.201.0-beta.1' : '3.0.1' }; };
  let versions = await newsLatest({ env: {}, now: 1_000, fetchJson: registry });
  assert.deepEqual(versions, { claude: '3.0.1', kimi: '3.0.1' });
  assert.deepEqual(asked.map((u) => u.replace('https://registry.npmjs.org/', '')).sort(), ['@anthropic-ai/claude-code/latest', '@moonshot-ai/kimi-code/latest', '@openai/codex/latest']);
  await newsLatest({ env: {}, now: 2_000, fetchJson: registry });
  assert.equal(asked.length, 3, 'a failed one is not asked again at once');
  asked = [];
  versions = await newsLatest({ env: {}, now: 1_000 + 31 * 60_000, fetchJson: async () => { throw new Error('offline'); } });
  assert.deepEqual(versions, {}, 'an offline check says nothing');
  assert.deepEqual(await newsLatest({ env: { NARON_NO_UPDATE_CHECK: '1' }, now: 9e9, fetchJson: registry }), {});
  assert.equal(asked.length, 0, 'the check can be turned off');
  assert.ok(newsVersionAtLeast('2.1.352 (Claude Code)', [2, 1, 352]));
  assert.ok(newsVersionAtLeast('codex-cli 0.180.0', [0, 179, 0]));
  assert.ok(!newsVersionAtLeast('2.1.112 (Claude Code)', [2, 1, 352]));
  assert.ok(!newsVersionAtLeast('', [0, 0, 1]));

  assert.equal(newsLetter('2.1.354', at()), null, 'no state file');
  write({ cachedGrowthBookFeatures: { tengu_x: flag } });
  const letter = newsLetter('2.1.354', at());
  assert.equal(letter.id, 'letter:holiday-test');
  assert.equal(letter.seen, false);
  assert.equal(letter.letter.front, 'Dear friend,\n\nThank you.\n\nThe team');
  assert.ok(newsLetter('2.1.354', at({ username: 'sam' })).letter.front.startsWith('Dear sam,'), 'the username without a Claude name');
  assert.equal(letter.letter.back, 'More usage.\n\n---\n\nP.S. Stickers.\n\nTerms: [example.com/t](https://example.com/t)');
  assert.equal(letter.letter.claim, 'Claim your stickers');
  assert.equal(newsLetter('2.1.351', at()), null, 'a Claude Code without /letter');
  assert.equal(newsLetter('2.1.354', at({ now: Date.parse(flag.from) - 1 })), null);
  assert.equal(newsLetter('2.1.354', at({ now: Date.parse(flag.until) })), null);
  write({
    seenVividSundaeId: 'holiday-test', oauthAccount: { displayName: 'Sam' },
    cachedFeatureFlags: { a: flag, b: { grantId: 'grant-1' } },
  });
  const seen = newsLetter('2.1.354', at());
  assert.equal(seen.seen, true);
  assert.ok(seen.letter.front.startsWith('Dear Sam,'));
  assert.ok(newsLetter('2.1.354', at({ username: 'other' })).letter.front.startsWith('Dear Sam,'));
  assert.ok(seen.letter.back.startsWith('A reset: ['), 'the words for a held grant');
  write([]);
  assert.equal(newsLetter('2.1.354', at()), null);

  const codex = path.join(home, '.codex');
  const rollout = (day, n) => {
    const dir = path.join(codex, 'sessions', '2026', '11', day);
    fs.mkdirSync(dir, { recursive: true });
    fs.writeFileSync(path.join(dir, `rollout-2026-11-${day}T10-00-0${n}-x.jsonl`), '');
  };
  for (const day of ['01', '02', '03', '04']) for (const n of [1, 2, 3]) rollout(day, n);
  assert.equal(newsRecap('codex-cli 0.179.0', at()), null, 'four days are not enough');
  rollout('05', 1);
  assert.equal(newsRecap('codex-cli 0.179.0', at()).id, 'recap:2026');
  assert.equal(newsRecap('codex-cli 0.179.0', at()).seen, false);
  assert.equal(newsRecap('codex-cli 0.178.9', at()), null);
  assert.equal(newsRecap('codex-cli 0.179.0', at({ now: Date.parse('2027-02-02T12:00:00Z') })), null);
  assert.equal(newsRecap('codex-cli 0.179.0', at({ now: Date.parse('2027-12-22T12:00:00Z') })), null);
  fs.writeFileSync(path.join(codex, 'config.toml'), '[tui]\nrecap_2026_seen = true\n');
  assert.equal(newsRecap('codex-cli 0.179.0', at()).seen, true);

  // agy's TUI NUX cards: locations 10/12 with trigger 0 and text, minus agy's dismissed UIDs and
  // expired/wrong-client/min-version ones; each gets a stable nux:<uid> id.
  const nux73 = { uid: 73, location: 'CASCADE_NUX_LOCATION_MANAGER_BOTTOM_LEFT', title: 'Auto is now the default agent mode', body: 'Press Shift+Tab to switch agent modes.', filter: { clients: ['NUX_CLIENT_ANTIGRAVITY'], subclients: ['cli'], expirationDate: '2026-12-31', versionFilter: { minVersion: '1.5.7' } } };
  const nuxList = newsAgyNuxList({ cascadeNuxes: [
    nux73,
    { uid: 88, location: 'CASCADE_NUX_LOCATION_MANAGER_BOTTOM_LEFT', title: 'Helium' },
    { uid: 89, location: 'CASCADE_NUX_LOCATION_TOOLBAR', title: 'Toolbar card' },
    { uid: 90, location: 12, trigger: 3, title: 'Triggered' },
    { uid: 91, location: 12, body: 'Body only', expirationDate: undefined, filter: { expirationDate: '2026-12-20' } },
    { uid: 92, location: 12, title: 'Old version', filter: { versionFilter: { minVersion: '1.7.0' } } },
    { uid: 93, location: 'CASCADE_NUX_LOCATION_CHAT_PANEL_BANNER', title: 'With link', learnMoreUrl: 'https://antigravity.google/docs', learnMoreButtonText: 'Read docs' },
  ] }, { dismissed: [88], version: '1.6.3', now });
  assert.deepEqual(nuxList.map((n) => n.id), ['nux:73', 'nux:93']);
  assert.equal(nuxList[0].title, 'Auto is now the default agent mode');
  assert.equal((nuxList[0].action, nuxList[0].url), null, 'a card without a link dismisses on its button');
  assert.equal(nuxList[0].action, 'Got it');
  assert.equal(nuxList[1].action, 'Read docs');
  assert.equal(nuxList[1].url, 'https://antigravity.google/docs');
  assert.deepEqual(newsAgyNuxList({ cascadeNuxes: [nux73] }, { dismissed: ['73'], version: '1.6.3', now }), [], 'already dismissed in agy');

  // newsAgyNuxes uses agy's OAuth access token read-only and returns null when expired or offline.
  const agyDir = path.join(home, '.gemini', 'antigravity-cli');
  fs.mkdirSync(path.join(agyDir, 'cache'), { recursive: true });
  const expIso = new Date(now + 3600_000).toISOString();
  fs.writeFileSync(path.join(agyDir, 'antigravity-oauth-token-unified'), JSON.stringify({ auth_method: 'consumer', token: { access_token: 'tok-secret', expiry: expIso } }));
  fs.writeFileSync(path.join(agyDir, 'cache', 'nux_state.json'), JSON.stringify({ dismissed: [88] }));
  let sentHeaders = null;
  const fetchedNux = await newsAgyNuxes({
    version: '1.6.3', env: {}, home, now,
    fetchJson: async (url, headers) => { sentHeaders = headers; return { cascadeNuxes: [nux73, { uid: 88, location: 10, title: 'Helium' }] }; },
  });
  assert.deepEqual(fetchedNux.map((n) => n.id), ['nux:73']);
  assert.equal(sentHeaders.authorization, 'Bearer tok-secret');
  assert.equal(sentHeaders['user-agent'], 'antigravity/cli/1.6.3');
  assert.equal(await newsAgyNuxes({ version: '1.6.3', env: {}, home, now: now + 7200_000, fetchJson: async () => { throw new Error('must not be called'); } }), null, 'expired token is not used');

  assert.deepEqual(newsArgs('letter'), { backend: 'claude', args: ['/letter'] });
  assert.equal(newsArgs('letter; rm -rf ~'), null);

  const root = path.join(path.dirname(fileURLToPath(import.meta.url)), '..');
  const read = (...parts) => fs.readFileSync(path.join(root, ...parts), 'utf8');
  assert.ok(read('android', 'app', 'build.gradle.kts').includes('src.resolve("news.mjs")'));
  assert.ok(read('bridge', 'termux-setup.sh').includes(' news.mjs '));
  assert.ok(read('bridge', 'server.mjs').includes("'news.mjs',"));
  if (process.platform !== 'win32') await realBridge();
  console.log('news-test: ok');
} finally {
  if (server) {
    const gone = new Promise((resolve) => { server.once('exit', resolve); });
    server.kill();
    await gone;
  }
  fs.rmSync(home, { recursive: true, force: true, maxRetries: 5, retryDelay: 100 });
}
