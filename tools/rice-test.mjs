// Test the Termux rice (bridge/server.mjs "Optional Termux appearance setup" section) against a temp HOME.
// No installs, no network: packages are skipped and the Nerd Font comes from a fake file:// URL.
//   node tools/rice-test.mjs [--keep]   (--keep leaves the temp HOME and prints its path)
// Requires bash on PATH for `bash -n`.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import assert from 'node:assert/strict';
import { spawn, spawnSync, execFileSync } from 'node:child_process';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { storagePaths } from '../bridge/storage.mjs';
for (const name of ['NARON_HOME', 'NARON_INSTANCE', 'XDG_DATA_HOME']) delete process.env[name];

const here = path.dirname(fileURLToPath(import.meta.url));
const src = fs.readFileSync(path.join(here, '..', 'bridge', 'server.mjs'), 'utf8');
const a = src.indexOf('const NARON_TERMUX_BLOCK_START');
const b = src.indexOf('const activeAuthProcs');
assert.ok(a > 0 && b > a, 'rice section markers not found');
const body = src.slice(a, b);
const AsyncFunction = Object.getPrototypeOf(async function () {}).constructor;
const rice = await new AsyncFunction(
  'fs', 'path', 'os', 'spawn', 'spawnSync', 'execFileSync', 'isTermuxEnv', 'storagePaths',
  `${body}\nreturn { applyTermuxAppearance, restoreTermuxAppearance, getTermuxAppearanceStatus, naronStarshipConfig, naronShellTheme, naronFastfetchConfig, naronBashBlock, termuxAppearancePaths, riceColors, contrastRatio };`,
)(fs, path, os, spawn, spawnSync, execFileSync, false, storagePaths);

const home = fs.mkdtempSync(path.join(os.tmpdir(), 'naron-rice-'));
const read = (p) => fs.readFileSync(p, 'utf8');
const P = rice.termuxAppearancePaths(home);
let failures = 0;
const step = async (name, fn) => {
  try { await fn(); console.log(`ok   ${name}`); } catch (e) { failures++; console.log(`FAIL ${name}\n     ${e.message}`); }
};
const bashN = (file) => {
  const r = spawnSync('bash', ['-n', file], { encoding: 'utf8' });
  assert.equal(r.status, 0, `bash -n ${file}: ${r.stderr}`);
};

// Pre-existing user files that must survive and be restored.
const ORIG_BASHRC = '# my bashrc\nalias gs="git status"\n';
const ORIG_FONT = Buffer.from('ORIGINAL-FONT');
fs.mkdirSync(path.join(home, '.termux'), { recursive: true });
fs.mkdirSync(path.join(home, '.config'), { recursive: true });
fs.writeFileSync(P.bashrc, ORIG_BASHRC);
fs.writeFileSync(P.termuxFont, ORIG_FONT);
fs.writeFileSync(P.starshipToml, '# user starship\n');
const fakeFont = path.join(home, 'fake-font.ttf');
fs.writeFileSync(fakeFont, Buffer.alloc(200_000, 7));
const internal = { skipInstall: true, termux: true, skipReload: true, allowWin32: true, fontUrl: pathToFileURL(fakeFont).href };
const dark = { bg: '#0b0d1c', fg: '#e6ebff', accent: '#2887ed', accent2: '#36bdd8', accent3: '#7fd6ee' };
const light = { bg: '#eceffb', fg: '#161a33', accent: '#2f6fd0', accent2: '#1f8fa8', accent3: '#4a9fc0' };

await step('first apply (dark, agy)', async () => {
  const r = await rice.applyTermuxAppearance({ theme: 'dark', agent: 'agy', palette: dark }, home, internal);
  assert.ok(r.ok, r.log);
  for (const f of [P.starshipToml, P.starshipPlain, P.fastfetchConfig, P.themeSh, P.stateEnv, P.termuxColors, P.termuxFont, P.bashrc, P.bashProfile]) {
    assert.ok(fs.existsSync(f), `missing ${f}`);
  }
  assert.equal(fs.statSync(P.termuxFont).size, 200_000, 'font installed');
  assert.ok(read(P.bashrc).startsWith(ORIG_BASHRC), 'user bashrc content kept');
  assert.equal(r.font, true);
  assert.equal(r.theme, 'dark');
  assert.ok(r.files.length === 9, `files in status: ${r.files.length}`);
});

await step('generated shell is valid bash', async () => {
  bashN(P.bashrc);
  bashN(P.themeSh);
  bashN(P.stateEnv);
});

await step('fastfetch config is valid JSON with the palette and custom Naron line', async () => {
  const json = JSON.parse(read(P.fastfetchConfig).replace(/^\/\/.*\n/, ''));
  assert.equal(json.logo.color['1'], '38;2;40;135;237');
  assert.ok(json.modules.some((m) => m.type === 'custom' && m.format.includes('agy')));
  for (const t of ['os', 'host', 'kernel', 'uptime', 'packages', 'shell', 'terminal', 'cpu', 'memory', 'disk']) {
    assert.ok(json.modules.some((m) => m.type === t), `module ${t}`);
  }
});

await step('starship has capsules, two lines, right prompt (and plain variant has none)', async () => {
  const t = read(P.starshipToml);
  assert.match(t, /right_format = /);
  assert.ok(t.includes('') && t.includes(''), 'rounded caps');
  assert.ok(t.includes('╰─❯') && t.includes('$line_break'));
  assert.ok(t.includes('fg:#2887ed'));
  assert.doesNotMatch(read(P.starshipPlain), /right_format/);
  assert.match(read(P.starshipPlain), /\$jobs\$line_break/);
});

await step('block is idempotent (reapply leaves bashrc/profile identical, one block)', async () => {
  const before = [read(P.bashrc), read(P.bashProfile)];
  await rice.applyTermuxAppearance({ theme: 'dark', agent: 'agy', palette: dark }, home, internal);
  assert.deepEqual([read(P.bashrc), read(P.bashProfile)], before);
  assert.equal(read(P.bashrc).split('# >>> naron-termux-appearance >>>').length - 1, 1);
});

await step('reapply removes legacy orbit-termux-appearance blocks that would reload ble.sh', async () => {
  const legacy = '# >>> orbit-termux-appearance >>>\nsource "$HOME/.local/share/blesh/ble.sh" --noattach\nble-attach\n# <<< orbit-termux-appearance <<<\n';
  fs.writeFileSync(P.bashrc, legacy + read(P.bashrc), 'utf8');
  fs.writeFileSync(P.bashProfile, '# >>> orbit-termux-appearance >>>\nsource "$HOME/.bashrc"\n# <<< orbit-termux-appearance <<<\n' + read(P.bashProfile), 'utf8');
  await rice.applyTermuxAppearance({ theme: 'dark', agent: 'agy', palette: dark }, home, internal);
  assert.ok(!read(P.bashrc).includes('orbit-termux-appearance'), 'legacy orbit block removed from .bashrc');
  assert.ok(!read(P.bashProfile).includes('orbit-termux-appearance'), 'legacy orbit block removed from .bash_profile');
  assert.equal(read(P.bashrc).split('# >>> naron-termux-appearance >>>').length - 1, 1);
});

await step('interactive startup loads ble once and defers app attachment', async () => {
  fs.mkdirSync(path.dirname(P.bleshEntry), { recursive: true });
  fs.writeFileSync(P.bleshEntry, `
    echo load
    BLE_VERSION=stub
    blehook() { if [[ $1 == PRECMD+=_naron_sync_theme ]]; then echo hook; fi; }
    bleopt() { :; }
    ble-attach() { BLE_ATTACHED=1; echo attach; }
  `);
  const startup = 'source ~/.bashrc; source ~/.bash_profile; source ~/.bashrc';
  for (const [prefix, app, expected] of [
    ['', '', ['load', 'hook', 'attach']],
    ['source ~/.local/share/blesh/ble.sh; ble-attach; ', '', ['load', 'attach', 'hook']],
    ['', '1', ['load', 'hook']],
  ]) {
    const result = spawnSync('bash', ['--noprofile', '--norc', '-ic', prefix + startup], {
      env: { HOME: home, PATH: '/usr/bin:/bin', TERM: 'xterm-256color', NARON_APP_SHELL: app, NARON_NO_GREETING: '1' },
      encoding: 'utf8',
    });
    assert.equal(result.status, 0, result.stderr);
    assert.deepEqual(result.stdout.trim().split(/\r?\n/), expected);
  }
});

await step('syncOnly re-themes without touching the font; original backups kept', async () => {
  const fontBefore = fs.statSync(P.termuxFont).mtimeMs;
  const r = await rice.applyTermuxAppearance({ theme: 'light', agent: 'claude', palette: light, syncOnly: true }, home, { ...internal, fontUrl: 'file:///nonexistent' });
  assert.ok(r.ok);
  assert.equal(r.theme, 'light');
  assert.equal(r.agent, 'claude');
  assert.equal(fs.statSync(P.termuxFont).mtimeMs, fontBefore);
  assert.ok(read(P.starshipToml).includes('fg:#2f6fd0') || read(P.starshipToml).includes('bg:#2f6fd0'));
  assert.match(read(P.stateEnv), /NARON_AGENT="claude"/);
  assert.equal(fs.readFileSync(path.join(P.backupsDir, 'bashrc.bak'), 'utf8'), ORIG_BASHRC, 'original bashrc backup preserved');
  assert.equal(fs.readFileSync(path.join(P.backupsDir, 'font.bak')).toString(), 'ORIGINAL-FONT');
  bashN(P.themeSh);
});

await step('light + dark capsules are readable (contrast >= 4.5 on filled capsules)', async () => {
  for (const [theme, pal] of [['dark', dark], ['light', light], ['light-color', null], ['black-hole', null]]) {
    for (const agent of ['agy', 'claude', 'codex', 'local']) {
      const c = rice.riceColors(theme, agent, pal);
      for (const [bg, fg] of [[c.accent, c.onAccent], [c.accent2, c.onAccent2], [c.accent3, c.onAccent3], [c.warn, c.onWarn]]) {
        assert.ok(rice.contrastRatio(bg, fg) >= 4.5, `${theme}/${agent}: ${fg} on ${bg} = ${rice.contrastRatio(bg, fg).toFixed(2)}`);
      }
    }
  }
});

await step('missing/failed font download is non-fatal', async () => {
  // Fresh HOME so the font marker is absent.
  const h2 = fs.mkdtempSync(path.join(os.tmpdir(), 'naron-rice2-'));
  const r = await rice.applyTermuxAppearance({ theme: 'dark', agent: 'agy' }, h2, { ...internal, fontUrl: 'file:///nonexistent/font.ttf' });
  assert.ok(r.ok);
  assert.match(r.log, /Nerd Font download skipped/);
  assert.ok(!fs.existsSync(rice.termuxAppearancePaths(h2).termuxFont));
  assert.equal(r.font, false);
  fs.rmSync(h2, { recursive: true, force: true });
});

await step('status reports applied files', async () => {
  const s = rice.getTermuxAppearanceStatus(home);
  assert.ok(s.applied && s.hasBackup && s.font);
  assert.ok(s.files.some((f) => f.path === P.fastfetchConfig));
});

await step('previous backup restores the pre-reapply files and pauses automatic sync', async () => {
  fs.appendFileSync(P.bashrc, '# local edit\n');
  const before = read(P.starshipToml);
  const applied = await rice.applyTermuxAppearance({ theme: 'dark', agent: 'codex' }, home, internal);
  assert.deepEqual(applied.backups.map((backup) => backup.id), ['original', 'previous']);
  const restored = rice.restoreTermuxAppearance(home, internal, 'previous');
  assert.ok(restored.ok && restored.applied && restored.syncPaused);
  assert.equal(restored.theme, 'light');
  assert.equal(read(P.starshipToml), before);
  assert.ok(read(P.bashrc).endsWith('# local edit\n'));
  await rice.applyTermuxAppearance({ theme: 'dark', agent: 'codex', syncOnly: true }, home, internal);
  assert.equal(read(P.starshipToml), before);
});

await step('restore puts originals back and removes created files', async () => {
  const r = await rice.restoreTermuxAppearance(home, internal);
  assert.ok(r.ok, r.log);
  assert.equal(read(P.bashrc), ORIG_BASHRC);
  assert.equal(fs.readFileSync(P.termuxFont).toString(), 'ORIGINAL-FONT');
  assert.equal(read(P.starshipToml), '# user starship\n');
  for (const f of [P.fastfetchConfig, P.themeSh, P.stateEnv, P.starshipPlain, P.bashProfile, P.termuxColors]) {
    assert.ok(!fs.existsSync(f), `still exists ${f}`);
  }
  assert.equal(rice.getTermuxAppearanceStatus(home).applied, false);
});

if (process.argv.includes('--keep')) console.log(`HOME kept at ${home}`);
else fs.rmSync(home, { recursive: true, force: true });
console.log(failures ? `\n${failures} FAILED` : '\nall passed');
process.exit(failures ? 1 : 0);
