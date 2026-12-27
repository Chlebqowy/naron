// Tests bridge/forge.mjs with throwaway repositories and a fake CLI; nothing goes online.
// node tools/forge-test.mjs
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { forgeAllowed, forgeCall, forgeParseRepo, forgeRepo } from '../bridge/forge.mjs';

const at = (host, slug) => ({ host, slug });
for (const [text, want] of [
  ['git@github.com:o/n.git', at('github.com', 'o/n')],
  ['git@github.com-work:o/n.git', at('github.com', 'o/n')],
  ['https://user:secret@github.com/o/n', at('github.com', 'o/n')],
  ['https://github.com/o/n/pull/12', at('github.com', 'o/n')],
  ['ssh://git@git.example.org:2222/g/sub/n.git', at('git.example.org', 'g/sub/n')],
  ['https://gitlab.com/g/sub/n/-/issues/3', at('gitlab.com', 'g/sub/n')],
  ['gitlab.com/g/n', at('gitlab.com', 'g/n')],
  ['o/n', at('github.com', 'o/n')],
  ['justaname', null],
  ['o/../n', null],
  ['', null],
]) assert.deepEqual(forgeParseRepo(text), want, text);

for (const [provider, method, p] of [
  ['github', 'GET', 'search/issues?q=x'], ['github', 'GET', 'repos/o/n/issues/1'], ['github', 'GET', 'repos/o/n/pulls/1/files?per_page=100'],
  ['github', 'GET', 'repos/o/n/contents/a/b.rs?ref=abc'], ['github', 'GET', 'repos/o/n/compare/a...b?per_page=1'], ['github', 'POST', 'repos/o/n/pulls/1/reviews'],
  ['gitlab', 'GET', 'projects/o%2Fn/issues?scope=all'], ['gitlab', 'GET', 'projects/o%2Fn/repository/files/a%2Fb.rs/raw?ref=x'], ['gitlab', 'POST', 'projects/o%2Fn/merge_requests/1/discussions'],
]) assert.ok(forgeAllowed(provider, method, p), p);
for (const [provider, method, p] of [
  ['github', 'DELETE', 'repos/o/n'], ['github', 'GET', 'repos/o/n'], ['github', 'GET', 'user/keys'], ['github', 'PUT', 'repos/o/n/pulls/1/merge'], ['github', 'POST', 'repos/o/n/issues'],
  ['github', 'GET', 'repos/o/n/contents/../../user/keys'], ['github', 'GET', 'repos/o/n/contents/%2e%2e/x'], ['gitlab', 'GET', 'users'], ['github', 'GET', 'graphql'], ['github', 'GET', '--help'],
]) assert.ok(!forgeAllowed(provider, method, p), p);

// Requests: through the CLI, or anonymously for reading when it isn't signed in.
const calls = [];
const cli = (answer) => async (cmd, args, opts) => { calls.push([cmd, args, opts]); return { ok: true, missing: false, err: '', out: Buffer.from('{"a":1}'), ...answer }; };
const msg = { provider: 'github', host: 'github.com', method: 'POST', path: 'repos/o/n/pulls/1/reviews', body: { body: 'x' } };
assert.deepEqual(await forgeCall(msg, { run: cli({}) }), { data: { a: 1 } });
assert.equal(calls[0][0], 'gh');
assert.equal(calls[0][2].input, '{"body":"x"}');
const never = async () => { throw new Error('went online'); };
assert.match((await forgeCall(msg, { run: cli({ ok: false, missing: true, out: Buffer.alloc(0) }), get: never })).error, /Install `gh`/);
const read = { ...msg, method: 'GET', body: null, path: 'repos/o/n/issues/1' };
const web = async (url, opts) => { assert.equal(url, 'https://api.github.com/repos/o/n/issues/1'); assert.ok(!opts.headers.Authorization); return new Response('{"b":2}'); };
assert.deepEqual(await forgeCall(read, { run: cli({ ok: false, err: 'To get started, please run: gh auth login' }), get: web }), { data: { b: 2 } });
const refused = cli({ ok: false, err: 'gh: Validation Failed (HTTP 422)', out: Buffer.from('{"message":"Validation Failed","errors":["line must be part of the diff"]}') });
assert.equal((await forgeCall(msg, { run: refused, get: never })).error, 'GitHub: Validation Failed: line must be part of the diff');
assert.match((await forgeCall({ ...read, raw: true }, { run: cli({ out: Buffer.from([1, 0, 2]) }) })).error, /Binary/);

// Repositories.
const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'forge-test-'));
try {
  const git = (dir, ...args) => execFileSync('git', ['-C', dir, ...args], { stdio: 'pipe' }).toString().trim();
  const work = path.join(tmp, 'work');
  fs.mkdirSync(work);
  git(work, 'init', '-q', '-b', 'main');
  const resolve = (p, base) => path.resolve(base || '/', p || '/');
  assert.deepEqual((await forgeRepo(work, '', resolve)).slug, '', 'no remote');
  git(work, 'remote', 'add', 'origin', 'https://gitlab.example.org/g/n.git');
  const own = await forgeRepo(work, '', resolve);
  assert.deepEqual([own.provider, own.host, own.slug, own.root, own.branch], ['gitlab', 'gitlab.example.org', 'g/n', fs.realpathSync(work), 'main']);
  const other = await forgeRepo(work, 'x/y', resolve);
  assert.deepEqual([other.host, other.slug, other.root, other.remotes], ['gitlab.example.org', 'x/y', '', ['gitlab.example.org/g/n']]);
  assert.match((await forgeRepo(work, 'nonsense', resolve)).error, /not a folder/);
  assert.match((await forgeRepo(tmp, '', resolve)).error, /Not a git/);
  assert.equal((await forgeRepo(tmp, work, resolve)).slug, 'g/n');
} finally {
  fs.rmSync(tmp, { recursive: true, force: true });
}
console.log('forge ok');
