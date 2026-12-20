#!/usr/bin/env node
// Tests Naron's Termux seccomp-unotify Bubblewrap helper (`bridge/bwrap/` + `bridge/bwrap.mjs`),
// packaging hooks, and end-to-end compatibility with `codex sandbox`.
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { execFileSync, spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';
import {
  readBwrapSources,
  ensureTermuxBwrap,
  buildCodexSandboxProbeArgs,
  runCodexSandboxProbe,
  prependPathDir,
} from '../bridge/bwrap.mjs';

const ROOT = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const WORK = fs.mkdtempSync(path.join(os.homedir(), '.naron-bwrap-test-'));

function cleanup() {
  fs.rmSync(WORK, { recursive: true, force: true });
}
process.on('exit', cleanup);

function runTest(name, fn) {
  return Promise.resolve().then(fn).then(() => {
    console.log(`ok   ${name}`);
  });
}

await runTest('packaging wires bwrap.mjs and bridge/bwrap across gradle, server, and scripts', () => {
  const gradle = fs.readFileSync(path.join(ROOT, 'android/app/build.gradle.kts'), 'utf8');
  const server = fs.readFileSync(path.join(ROOT, 'bridge/server.mjs'), 'utf8');
  const setup = fs.readFileSync(path.join(ROOT, 'bridge/termux-setup.sh'), 'utf8');
  const installer = fs.readFileSync(path.join(ROOT, 'bridge/install-codex.sh'), 'utf8');

  assert.match(gradle, /"bwrap\.mjs"/);
  assert.match(gradle, /inputs\.dir\(src\.resolve\("bwrap"\)\)/);
  assert.match(gradle, /BUNDLED_BWRAP_SRC/);
  assert.match(server, /const BUNDLED_BWRAP_SRC = null;/);
  assert.match(server, /'bwrap\.mjs'/);
  assert.match(setup, /\bbwrap\.mjs\b/);
  assert.match(setup, /--setup-bwrap/);
  assert.match(installer, /--setup-bwrap/);
});

const sources = readBwrapSources(path.join(ROOT, 'bridge/bwrap'));
let compiledBin = '';
const binDir = path.join(WORK, 'bin');

await runTest('ensureTermuxBwrap compiles bridge/bwrap and caches by source hash', () => {
  assert.ok(sources['main.c'], 'main.c loaded');
  assert.ok(sources['fs.c'], 'fs.c loaded');

  const srcDir = path.join(WORK, 'src');
  // Pass a PATH without system bwrap so ensureTermuxBwrap builds our seccomp helper here too.
  const noSystemBwrapDir = path.join(WORK, 'cc-only');
  fs.mkdirSync(noSystemBwrapDir, { recursive: true });
  for (const tool of ['clang', 'gcc', 'cc', 'ld', 'as', 'ar', 'true']) {
    const found = spawnSync('which', [tool], { encoding: 'utf8' });
    if (found.status === 0 && found.stdout.trim()) {
      const target = found.stdout.trim();
      try { fs.symlinkSync(target, path.join(noSystemBwrapDir, tool)); } catch {}
    }
  }
  const env = { ...process.env, PATH: noSystemBwrapDir };
  const first = ensureTermuxBwrap({ sources, srcDir, binDir, env, trueBin: '/usr/bin/true' });
  assert.equal(first.ok, true, first.reason || 'compile failed');
  assert.equal(first.compiled, true);
  compiledBin = first.binPath;

  const second = ensureTermuxBwrap({ sources, srcDir, binDir, env, trueBin: '/usr/bin/true' });
  assert.equal(second.ok, true);
  assert.equal(second.cached, true);
});

await runTest('Termux setup extracts complete C sources from the single-line APK bundle', () => {
  const home = path.join(WORK, 'apk');
  const script = path.join(home, 'install-codex.sh');
  const env = { ...process.env, TERMUX_VERSION: 'test', PREFIX: home, HOME: home, XDG_STATE_HOME: home };
  fs.mkdirSync(path.join(home, 'bin'), { recursive: true });
  fs.symlinkSync('/usr/bin/false', path.join(home, 'bin', 'bwrap'));
  fs.symlinkSync('/usr/bin/true', path.join(home, 'bin', 'true'));
  fs.copyFileSync(path.join(ROOT, 'bridge/install-codex.sh'), script);
  fs.writeFileSync(path.join(home, 'server.mjs'), `const BUNDLED_BWRAP_SRC = ${JSON.stringify(sources)};\n`);
  execFileSync('bash', [script, '--setup-bwrap'], { env });
  const extracted = readBwrapSources(path.join(home, 'naron', 'bwrap-src'));
  assert.deepEqual(Object.keys(extracted), Object.keys(sources));
  assert.deepEqual(extracted, sources);
});

await runTest('detects both current and legacy codex sandbox CLI syntaxes', () => {
  const fakeModern = path.join(WORK, 'fake-codex-modern');
  fs.writeFileSync(fakeModern, '#!/usr/bin/env bash\necho "Usage: codex sandbox [OPTIONS] [COMMAND]..."\n', { mode: 0o755 });
  assert.deepEqual(
    buildCodexSandboxProbeArgs(fakeModern, 'read-only', '/usr/bin/true', process.env),
    ['sandbox', '-c', 'sandbox_mode=read-only', '--', '/usr/bin/true'],
  );

  const fakeLegacy = path.join(WORK, 'fake-codex-legacy');
  fs.writeFileSync(fakeLegacy, '#!/usr/bin/env bash\necho "Commands:"\necho "  linux  Run Linux sandbox"\n', { mode: 0o755 });
  assert.deepEqual(
    buildCodexSandboxProbeArgs(fakeLegacy, 'workspace-write', '/usr/bin/true', process.env),
    ['sandbox', 'linux', '--sandbox-mode', 'workspace-write', '--', '/usr/bin/true'],
  );
});

await runTest('seccomp-unotify bwrap enforces filesystem, symlink, hardlink, hidden, and socket isolation', () => {
  const ws = path.join(WORK, 'ws');
  const sibling = path.join(WORK, 'sibling');
  const hidden = path.join(WORK, 'hidden');
  fs.mkdirSync(path.join(ws, '.git'), { recursive: true });
  fs.mkdirSync(sibling, { recursive: true });
  fs.mkdirSync(hidden, { recursive: true });

  fs.writeFileSync(path.join(ws, 'input'), 'inside\n');
  fs.writeFileSync(path.join(ws, '.git', 'config'), 'protected\n');
  fs.writeFileSync(path.join(sibling, 'secret'), 'outside\n');
  fs.writeFileSync(path.join(hidden, 'token'), 'secret-token\n');
  fs.symlinkSync('../sibling', path.join(ws, 'outside-link'));
  fs.linkSync(path.join(sibling, 'secret'), path.join(ws, 'hardlink'));

  const script = `
    set -euo pipefail
    test "$(cat input)" = "inside"
    test "$(cat <(echo procsub))" = "procsub"
    echo ok > out.txt
    echo ok >/dev/null
    mkdir -p a/b && mv a/b a/c && rm -rf a
    chmod 0644 out.txt
    touch out.txt
    ln -s ../sibling/dangling_out dangling
    if echo bad > dangling 2>/dev/null; then exit 10; fi
    if echo bad > .git/config 2>/dev/null; then exit 11; fi
    if echo bad > .agents/evil 2>/dev/null; then exit 12; fi
    if mkdir .codex 2>/dev/null; then exit 13; fi
    if mv .git .git-moved 2>/dev/null; then exit 14; fi
    if echo bad > ../sibling/evil 2>/dev/null; then exit 15; fi
    if echo bad > outside-link/evil 2>/dev/null; then exit 16; fi
    if echo bad > hardlink 2>/dev/null; then exit 17; fi
    if ln ../sibling/secret hardcopy 2>/dev/null; then exit 18; fi
    if cat '${hidden}/token' 2>/dev/null; then exit 19; fi
    if ls '${hidden}' 2>/dev/null; then exit 20; fi
    if truncate -s 0 .git/config 2>/dev/null; then exit 21; fi
    if chmod 0777 .git/config 2>/dev/null; then exit 22; fi
    python3 -c '
import os, socket, errno
for fam in (socket.AF_INET, socket.AF_INET6, socket.AF_UNIX):
    try:
        socket.socket(fam, socket.SOCK_STREAM)
        raise SystemExit(30)
    except OSError as e:
        assert e.errno == errno.EPERM, e
a, b = socket.socketpair()
os.write(a.fileno(), b"z")
assert os.read(b.fileno(), 1) == b"z"
a.close(); b.close()
fd = os.open("../sibling/secret", os.O_RDONLY)
try:
    os.open(f"/proc/self/fd/{fd}", os.O_WRONLY)
    raise SystemExit(31)
except OSError as e:
    assert e.errno in (errno.EROFS, errno.EPERM, errno.EACCES), e
os.close(fd)
'
  `;

  execFileSync(compiledBin, [
    '--as-pid-1', '--new-session', '--die-with-parent',
    '--ro-bind', '/', '/',
    '--dev', '/dev',
    '--bind', ws, ws,
    '--ro-bind', path.join(ws, '.git'), path.join(ws, '.git'),
    '--perms', '555', '--tmpfs', path.join(ws, '.agents'), '--remount-ro', path.join(ws, '.agents'),
    '--perms', '555', '--tmpfs', path.join(ws, '.codex'), '--remount-ro', path.join(ws, '.codex'),
    '--perms', '000', '--tmpfs', hidden, '--remount-ro', hidden,
    '--unshare-user', '--unshare-pid', '--unshare-ipc', '--unshare-net',
    '--cap-drop', 'ALL',
    '--chdir', ws,
    '--', '/bin/bash', '-c', script,
  ], { stdio: 'pipe' });

  assert.equal(fs.readFileSync(path.join(ws, 'out.txt'), 'utf8'), 'ok\n');
  assert.equal(fs.readFileSync(path.join(ws, '.git', 'config'), 'utf8'), 'protected\n');
  assert.equal(fs.readFileSync(path.join(sibling, 'secret'), 'utf8'), 'outside\n');
  assert.equal(fs.existsSync(path.join(sibling, 'dangling_out')), false);
});

await runTest('native Termux Codex keeps session access but confines commands and direct edits', async () => {
  const cwd = path.join(WORK, 'native project');
  const state = path.join(cwd, '.codex');
  fs.mkdirSync(state, { recursive: true });
  const env = { ...process.env, HOME: cwd, CODEX_HOME: state };
  const opts = { trueBin: '/usr/bin/true', bwrapOpts: { sources, binDir, srcDir: path.join(WORK, 'src') } };
  const fake = path.join(WORK, 'native-codex');
  fs.writeFileSync(fake, `#!/usr/bin/env python3
import errno, os, socket, sys
if sys.argv[1] == "--version":
    sys.exit(os.environ.get("VERSION_ERROR"))
if sys.argv[1] == "sandbox":
    if sys.argv[2] == "--help": sys.exit(0)
    sys.exit(os.environ.get("PROBE_ERROR", "Error: \`codex sandbox\` is not supported on this operating system"))
assert sys.argv[1] == "exec"
writable = sys.argv[2] == "workspace-write"
socket.socket().close()
open(".codex/session", "w").write("saved")

def check(path, allowed):
    try:
        with open(path, "w") as f: f.write("ok")
    except OSError as e:
        assert not allowed and e.errno in (errno.EROFS, errno.EPERM, errno.EACCES), e
    else:
        assert allowed, path

check("direct", writable)
check("../outside", False)
pid = os.fork()
if pid == 0:
    try: socket.socket()
    except OSError as e: assert e.errno == errno.EPERM
    else: raise AssertionError("child network access")
    check("command", writable)
    for name in ["../outside", ".codex/session", ".git", ".agents", ".naron"]:
        check(name, False)
    sys.exit(0)
assert os.waitpid(pid, 0)[1] == 0
`, { mode: 0o755 });
  for (const mode of ['read-only', 'workspace-write']) {
    const wrapper = await runCodexSandboxProbe(fake, mode, cwd, env, opts);
    assert.equal(wrapper.bin, compiledBin);
    execFileSync(wrapper.bin, [...wrapper.args, 'exec', mode], { cwd, env });
    assert.equal(fs.readFileSync(path.join(state, 'session'), 'utf8'), 'saved');
    for (const file of ['direct', 'command']) {
      assert.equal(fs.existsSync(path.join(cwd, file)), mode === 'workspace-write');
    }
  }
  const denied = { ...env, PROBE_ERROR: 'Error: Permission denied (os error 13)' };
  for (const mode of ['read-only', 'workspace-write']) {
    const wrapper = await runCodexSandboxProbe(fake, mode, cwd, denied, opts);
    assert.equal(wrapper.bin, compiledBin);
    execFileSync(wrapper.bin, [...wrapper.args, 'exec', mode], { cwd, env: denied });
  }
  await assert.rejects(runCodexSandboxProbe(fake, 'read-only', cwd,
    { ...denied, VERSION_ERROR: 'CLI unavailable' }, opts), /os error 13.*Naron helper: CLI unavailable/s);
  await assert.rejects(runCodexSandboxProbe(fake, 'read-only', cwd,
    { ...env, PROBE_ERROR: 'broken sandbox' }, opts), /broken sandbox/);
  await assert.rejects(runCodexSandboxProbe(fake, 'read-only', cwd, env,
    { ...opts, trueBin: '/usr/bin/false' }), /could not start the read-only sandbox/);
});

const hasCodex = spawnSync('which', ['codex'], { stdio: 'ignore' }).status === 0;
if (hasCodex) {
  await runTest('real codex sandbox passes read-only and workspace-write through naron-bwrap', async () => {
    const ws = path.join(WORK, 'codex-ws');
    fs.mkdirSync(path.join(ws, '.git'), { recursive: true });
    fs.writeFileSync(path.join(ws, 'hello.txt'), 'world\n');
    fs.writeFileSync(path.join(ws, '.git', 'config'), 'safe\n');

    const env = prependPathDir({ ...process.env }, binDir);
    await runCodexSandboxProbe('codex', 'read-only', ws, env, { trueBin: '/usr/bin/true' });
    await runCodexSandboxProbe('codex', 'workspace-write', ws, env, { trueBin: '/usr/bin/true' });

    const out = execFileSync(
      'codex',
      ['sandbox', '-c', 'sandbox_mode=workspace-write', '--', '/bin/bash', '-c', 'cat hello.txt && echo written > out.txt'],
      { cwd: ws, env, encoding: 'utf8' },
    );
    assert.equal(out.trim(), 'world');
    assert.equal(fs.readFileSync(path.join(ws, 'out.txt'), 'utf8'), 'written\n');
  });
}

console.log('all bwrap tests passed');
