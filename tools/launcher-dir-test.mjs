// Where Naron's launcher folder is: XDG by default, the older ~/.naron (~/.naron-testing) when that is
// where an install already is, and never a mix. Three implementations must agree on every case: the
// shell of the app (`env` in Termux.kt), the setup scripts (naron_resolve_home in
// bridge/naron-setup-lib.sh) and the bridge (launcherDir in bridge/storage.mjs).
//   node tools/launcher-dir-test.mjs
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const root = new URL('..', import.meta.url).pathname;
const lib = path.join(root, 'bridge', 'naron-setup-lib.sh');

// The shell Termux.kt builds, with Kotlin's string escapes undone.
function kotlinEnv(instance) {
  const src = fs.readFileSync(path.join(root, 'android/app/src/main/java/io/github/chlebqowy/naron/Termux.kt'), 'utf8');
  const body = src.slice(src.indexOf('fun env(ctx: Context): String'), src.indexOf('/** Starts the bridge'));
  const literals = [...body.matchAll(/"((?:[^"\\]|\\.)*)"/g)].map((m) => m[1]);
  const text = literals.slice(literals.findIndex((l) => l.startsWith("NARON_INSTANCE='"))).join('');
  return text
    .replace(/\\(["$\\])/g, '$1')
    .replace("'$instance'", `'${instance}'`)
    .replace('${localPort(ctx)}', instance ? '8797' : '8787')
    .replace("${ctx.packageName}", 'io.github.chlebqowy.naron');
}

async function nodeDir(home, env, instance) {
  const run = spawnSync(process.execPath, ['--input-type=module', '-e',
    `import { storagePaths } from ${JSON.stringify(path.join(root, 'bridge', 'storage.mjs'))};` +
    `process.stdout.write(storagePaths(${JSON.stringify(home)}).launcher);`],
  { env: { ...env, NARON_INSTANCE: instance }, encoding: 'utf8' });
  assert.equal(run.status, 0, run.stderr);
  return run.stdout;
}

const sh = (script, env) => {
  const r = spawnSync('bash', ['-c', script], { env, encoding: 'utf8' });
  assert.equal(r.status, 0, r.stderr);
  return r.stdout;
};

let home;
const touch = (dir) => { fs.mkdirSync(dir, { recursive: true }); fs.writeFileSync(path.join(dir, 'start-bridge.sh'), '#!/bin/sh\n'); };
const cases = [];
const check = (name, instance, expected, { xdg, setup = () => {} } = {}) => cases.push({ name, instance, expected, xdg, setup });

check('a fresh phone uses the XDG folder', '', (h) => `${h}/.local/share/naron/launcher`);
check('an older install keeps ~/.naron', '', (h) => `${h}/.naron`, { setup: (h) => touch(`${h}/.naron`) });
check('both folders: the XDG one wins, ~/.naron is left alone', '', (h) => `${h}/.local/share/naron/launcher`,
  { setup: (h) => { touch(`${h}/.naron`); touch(`${h}/.local/share/naron/launcher`); } });
check('leftovers without a launcher do not count as an install', '', (h) => `${h}/.local/share/naron/launcher`,
  { setup: (h) => fs.mkdirSync(`${h}/.naron/bootstrap-parts`, { recursive: true }) });
check('XDG_DATA_HOME is honoured', '', (h) => `${h}/data/naron/launcher`, { xdg: (h) => `${h}/data` });
check('an install in the default folder is found when XDG_DATA_HOME points elsewhere', '', (h) => `${h}/.local/share/naron/launcher`,
  { xdg: (h) => `${h}/data`, setup: (h) => touch(`${h}/.local/share/naron/launcher`) });
check('a relative XDG_DATA_HOME is ignored', '', (h) => `${h}/.local/share/naron/launcher`, { xdg: () => 'relative/data' });
check('Naron Testing is its own folder', 'testing', (h) => `${h}/.local/share/naron-testing/launcher`);
check('Naron Testing is not Naron: ~/.naron is not its install', 'testing', (h) => `${h}/.local/share/naron-testing/launcher`,
  { setup: (h) => touch(`${h}/.naron`) });
check('Naron Testing keeps an older ~/.naron-testing', 'testing', (h) => `${h}/.naron-testing`, { setup: (h) => touch(`${h}/.naron-testing`) });

try {
  for (const c of cases) {
    home = fs.mkdtempSync(path.join(os.tmpdir(), 'naron-launcher-'));
    const env = { PATH: process.env.PATH, HOME: home, PREFIX: `${home}/prefix` };
    if (c.xdg) env.XDG_DATA_HOME = c.xdg(home);
    c.setup(home);
    const expected = c.expected(home);
    const fromLib = sh(`NARON_INSTANCE='${c.instance}'; . ${lib}; printf %s "$NARON_HOME"`, env);
    const fromKotlin = sh(`${kotlinEnv(c.instance)} printf %s "$NARON_HOME"`, env);
    const fromBridge = await nodeDir(home, env, c.instance);
    assert.deepEqual([fromLib, fromKotlin, fromBridge], [expected, expected, expected], c.name);
    console.log(`ok   ${c.name}`);
    fs.rmSync(home, { recursive: true, force: true });
  }
  // What the app exports wins everywhere, so a script started by it cannot disagree.
  home = fs.mkdtempSync(path.join(os.tmpdir(), 'naron-launcher-'));
  touch(`${home}/.naron`);
  const given = `${home}/elsewhere`;
  const env = { PATH: process.env.PATH, HOME: home, NARON_HOME: given };
  assert.equal(sh(`. ${lib}; printf %s "$NARON_HOME"`, env), given);
  assert.equal(await nodeDir(home, env, ''), given);
  console.log('ok   an exported NARON_HOME wins');
  console.log('launcher-dir ok');
} finally {
  if (home) fs.rmSync(home, { recursive: true, force: true });
}
