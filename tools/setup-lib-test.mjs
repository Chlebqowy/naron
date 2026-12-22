// bridge/naron-setup-lib.sh: the shared lock, the status file, the storage check, and failure
// classification, run in a scratch HOME with a fake `df`.
import assert from 'node:assert/strict';
import { spawn, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const lib = new URL('../bridge/naron-setup-lib.sh', import.meta.url).pathname;
const home = fs.mkdtempSync(path.join(os.tmpdir(), 'naron-setup-'));
const bin = path.join(home, 'bin');
fs.mkdirSync(path.join(home, 'prefix', 'tmp'), { recursive: true });
fs.mkdirSync(bin);
const free = (mb) => fs.writeFileSync(path.join(bin, 'df'), `#!/bin/sh\necho "Filesystem 1M-blocks Used Available Use% Mounted"\necho "x 1000 1 $((${mb} * 1024)) 1% /"\n`, { mode: 0o755 });
free(5000);
const env = { ...process.env, HOME: home, PREFIX: path.join(home, 'prefix'), TMPDIR: path.join(home, 'prefix', 'tmp'), PATH: `${bin}:${process.env.PATH}` };
for (const name of ['NARON_SETUP_LOCKED', 'NARON_HOME', 'NARON_INSTANCE', 'XDG_DATA_HOME']) delete env[name];
const launcher = path.join(home, '.local', 'share', 'naron', 'launcher');
const status = () => JSON.parse(fs.readFileSync(path.join(launcher, 'setup-status.json'), 'utf8'));
const run = (script, extra = {}) => spawnSync('bash', ['-c', `set -euo pipefail; . ${lib}; ${script}`], { env: { ...env, ...extra }, encoding: 'utf8' });

try {
  // A setup that finishes.
  let r = run('naron_begin packages "Checking" 100; naron_step "Working"; naron_done "All set"');
  assert.equal(r.status, 0, r.stderr);
  assert.deepEqual({ ...status(), pid: 0, updated: 0 }, { v: 1, stage: 'packages', state: 'done', error: '', message: 'All set', pid: 0, updated: 0 });

  // Not enough storage stops it with a reason, before anything is installed.
  free(50);
  r = run('naron_begin packages "Checking" 700; echo SHOULD-NOT-RUN');
  assert.equal(r.status, 1);
  assert.ok(!r.stdout.includes('SHOULD-NOT-RUN'));
  assert.equal(status().error, 'storage');
  assert.match(status().message, /50 MB left/);
  free(5000);

  // A second setup while one runs is refused, and the first one's lock is not disturbed.
  const first = spawn('bash', ['-c', `set -e; . ${lib}; naron_begin packages "Long" 0; sleep 3; naron_done fine`], { env });
  await new Promise((resolve) => setTimeout(resolve, 600));
  r = run('naron_begin agent:claude "Second" 0; echo SHOULD-NOT-RUN');
  assert.equal(r.status, 75);
  assert.ok(!r.stdout.includes('SHOULD-NOT-RUN'));
  assert.equal(status().state, 'running', 'the running setup keeps its status');
  assert.match(r.stderr, /already running/);
  await new Promise((resolve) => first.on('close', resolve));
  assert.equal(status().state, 'done');
  // The lock is gone with it.
  assert.equal(run('naron_begin packages "Again" 0; naron_done ok').status, 0);

  // A script it started takes part and reports nothing of its own.
  r = run(`naron_begin packages "Outer" 0; bash -c '. ${lib}; naron_begin agent "Inner" 0; naron_fail other "inner problem"' || true; echo still-here`);
  assert.match(r.stdout, /still-here/);
  assert.equal(status().state, 'running');
  assert.equal(status().stage, 'packages');

  // A crash is reported as one, and a finished one is not.
  r = run('naron_begin packages "Crash" 0; false');
  assert.equal(r.status, 1);
  assert.equal(status().state, 'failed');

  // Failures are told apart.
  const classify = (text) => {
    const file = path.join(home, 'out.txt');
    fs.writeFileSync(file, text);
    return run(`naron_classify ${file}`).stdout.trim();
  };
  assert.equal(classify('E: Could not resolve host'), 'network');
  assert.equal(classify('tar: write error: No space left on device'), 'storage');
  assert.equal(classify('E: Unmet dependencies. Try apt --fix-broken install'), 'dependency');
  assert.equal(classify('something odd'), 'other');
  r = run('naron_begin packages "Run" 0; naron_run "Could not install." bash -c "echo Failed to connect >&2; exit 3"');
  assert.equal(status().error, 'network');
  assert.match(status().message, /internet connection/);
  r = run('naron_begin packages "Run" 0; naron_run "Could not install." echo fine; naron_done ok');
  assert.equal(r.status, 0);
  // Quotes and newlines in a message never break the file.
  run('naron_begin packages "a \\"quoted\\" line\\nnext" 0; naron_done "x"');
  JSON.parse(fs.readFileSync(path.join(launcher, 'setup-status.json'), 'utf8'));
  console.log('setup-lib ok');
} finally {
  fs.rmSync(home, { recursive: true, force: true });
}
