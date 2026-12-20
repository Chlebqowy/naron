// Termux seccomp-unotify Bubblewrap helper: source sync, on-device build, and Codex sandbox probe.
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import crypto from 'node:crypto';
import { execFile, spawnSync } from 'node:child_process';

const BWRAP_SRC_RE = /^[a-z0-9_-]+\.[ch]$/;

export function readBwrapSources(dir) {
  const out = {};
  let names = [];
  try { names = fs.readdirSync(dir); } catch { return out; }
  for (const name of names.sort()) {
    if (!BWRAP_SRC_RE.test(name)) continue;
    out[name] = fs.readFileSync(path.join(dir, name), 'utf8').replace(/\r\n/g, '\n');
  }
  return out;
}

export function hashBwrapSources(sources) {
  const h = crypto.createHash('sha256');
  for (const name of Object.keys(sources).sort()) {
    if (!BWRAP_SRC_RE.test(name)) continue;
    h.update(name);
    h.update('\0');
    h.update(sources[name]);
    h.update('\0');
  }
  return h.digest('hex').slice(0, 16);
}

export function syncBwrapSources(sources, srcDir) {
  const entries = Object.entries(sources || {}).filter(([name]) => BWRAP_SRC_RE.test(name));
  if (!entries.length) return '';
  fs.mkdirSync(srcDir, { recursive: true });
  const keep = new Set();
  for (const [name, content] of entries) {
    keep.add(name);
    const dst = path.join(srcDir, name);
    let existing = null;
    try { existing = fs.readFileSync(dst, 'utf8'); } catch {}
    if (existing !== content) fs.writeFileSync(dst, content, 'utf8');
  }
  try {
    for (const name of fs.readdirSync(srcDir)) {
      if (BWRAP_SRC_RE.test(name) && !keep.has(name)) {
        fs.rmSync(path.join(srcDir, name), { force: true });
      }
    }
  } catch {}
  return hashBwrapSources(sources);
}

export function prependPathDir(env, dir) {
  if (!dir) return env;
  const current = String(env.PATH || '');
  const parts = current ? current.split(path.delimiter) : [];
  if (parts[0] === dir) return env;
  const next = [dir, ...parts.filter((p) => p && p !== dir)].join(path.delimiter);
  env.PATH = next;
  return env;
}

function stripDirFromPath(pathValue, dir) {
  const resolved = path.resolve(dir);
  return String(pathValue || '')
    .split(path.delimiter)
    .filter((p) => p && path.resolve(p) !== resolved)
    .join(path.delimiter);
}

function findCCompiler(env) {
  for (const cc of ['clang', 'gcc', 'cc']) {
    const res = spawnSync(cc, ['--version'], { env, stdio: 'ignore', timeout: 3000 });
    if (!res.error && res.status === 0) return cc;
  }
  return null;
}

export function nativeBwrapWorks(env, excludeBinDir, trueBin) {
  const cleanEnv = { ...env, PATH: stripDirFromPath(env.PATH, excludeBinDir) };
  const probeTrue = trueBin || (fs.existsSync('/usr/bin/true') ? '/usr/bin/true' : '/bin/true');
  const res = spawnSync(
    'bwrap',
    ['--unshare-user', '--ro-bind', '/', '/', '--', probeTrue],
    { env: cleanEnv, stdio: 'ignore', timeout: 5000 },
  );
  return !res.error && res.status === 0;
}

export function ensureTermuxBwrap({ sources, srcDir, binDir, env, trueBin, requireHelper = false }) {
  const srcHash = syncBwrapSources(sources, srcDir);
  if (!srcHash) return { ok: false, reason: 'No Termux bubblewrap sources available.' };

  const binPath = path.join(binDir, 'bwrap');
  const hashPath = path.join(binDir, 'bwrap.hash');
  try {
    const existingHash = fs.readFileSync(hashPath, 'utf8').trim();
    fs.accessSync(binPath, fs.constants.X_OK);
    if (existingHash === srcHash) {
      return { ok: true, binDir, binPath, cached: true };
    }
  } catch {}

  if (!requireHelper && nativeBwrapWorks(env, binDir, trueBin)) {
    return { ok: true, native: true };
  }

  const cc = findCCompiler(env);
  if (!cc) {
    return { ok: false, missingCompiler: true, reason: 'No C compiler (clang/gcc) found on PATH.' };
  }

  const cFiles = Object.keys(sources)
    .filter((name) => BWRAP_SRC_RE.test(name) && name.endsWith('.c'))
    .sort()
    .map((name) => path.join(srcDir, name));
  if (!cFiles.length) return { ok: false, reason: 'No C source files found.' };

  fs.mkdirSync(binDir, { recursive: true });
  const tmpBin = path.join(binDir, `.bwrap.tmp.${process.pid}`);
  const build = spawnSync(
    cc,
    ['-std=gnu11', '-O2', '-Wall', '-Wextra', '-pthread', ...cFiles, '-o', tmpBin],
    { env, encoding: 'utf8', timeout: 60_000 },
  );
  if (build.error || build.status !== 0) {
    try { fs.rmSync(tmpBin, { force: true }); } catch {}
    const detail = (build.stderr || build.stdout || build.error?.message || 'compilation failed').trim();
    return { ok: false, reason: `Failed to compile Termux bubblewrap helper (${cc}): ${detail}` };
  }

  fs.chmodSync(tmpBin, 0o755);
  fs.renameSync(tmpBin, binPath);
  fs.writeFileSync(hashPath, `${srcHash}\n`, 'utf8');
  return { ok: true, binDir, binPath, compiled: true };
}

const codexSandboxSyntaxCache = new Map();

export function detectCodexSandboxSyntax(bin, env) {
  if (codexSandboxSyntaxCache.has(bin)) return codexSandboxSyntaxCache.get(bin);
  const res = spawnSync(bin, ['sandbox', '--help'], {
    env,
    encoding: 'utf8',
    timeout: 5000,
    shell: process.platform === 'win32',
  });
  const help = `${res.stdout || ''}\n${res.stderr || ''}`;
  // Older Codex CLI had `codex sandbox linux --sandbox-mode <mode> -- <cmd>`.
  // Newer Codex CLI (0.178+) takes `codex sandbox -c sandbox_mode=<mode> -- <cmd>`.
  const syntax = /^\s+linux\b/m.test(help) ? 'legacy-linux' : 'config-flag';
  if (!res.error && res.status === 0) codexSandboxSyntaxCache.set(bin, syntax);
  return syntax;
}

export function buildCodexSandboxProbeArgs(bin, mode, trueBin, env) {
  const syntax = detectCodexSandboxSyntax(bin, env);
  if (syntax === 'legacy-linux') {
    return ['sandbox', 'linux', '--sandbox-mode', mode, '--', trueBin];
  }
  return ['sandbox', '-c', `sandbox_mode=${mode}`, '--', trueBin];
}

// The native Termux CLI accepts --sandbox on exec but lacks the Linux
// sandbox backend. Enclose the entire turn, including direct file edits.
function nativeCodexArgs(mode, cwd, env) {
  const workspace = fs.realpathSync(cwd);
  const home = env.HOME || os.homedir();
  const state = path.resolve(cwd, env.CODEX_HOME || path.join(home, '.codex'));
  const args = ['--new-session', '--die-with-parent', '--ro-bind', '/', '/', '--dev', '/dev'];
  if (mode === 'workspace-write') {
    if (workspace === '/') throw new Error('Choose a project directory for workspace-write.');
    args.push('--bind', workspace, workspace);
    for (const name of ['.git', '.agents', '.codex', '.naron']) {
      const protectedPath = path.join(workspace, name);
      args.push('--ro-bind', protectedPath, protectedPath);
    }
  }
  return [...args, '--naron-codex-home', state, '--'];
}

function sandboxProbeError(bin, args, cwd, env) {
  return new Promise((resolve) => {
    execFile(bin, args, { cwd, env, timeout: 15_000 }, (error, stdout, stderr) => {
      resolve(error ? stderr.trim() || stdout.trim() || error.message : '');
    });
  });
}

export function runCodexSandboxProbe(bin, mode, cwd, env, { trueBin, bwrapOpts } = {}) {
  const probeTrue = trueBin || path.join(process.env.PREFIX || '/data/data/com.termux/files/usr', 'bin', 'true');
  const build = (requireHelper) => ensureTermuxBwrap({ ...bwrapOpts, env, trueBin: probeTrue, requireHelper });
  let built = bwrapOpts && build(false);
  if (built?.binDir) prependPathDir(env, built.binDir);
  const probeArgs = buildCodexSandboxProbeArgs(bin, mode, probeTrue, env);
  return sandboxProbeError(bin, probeArgs, cwd, env).then(async (reason) => {
    if (!reason) return null;
    // A native CLI can fail while initializing its sandbox on Android. Only
    // retry CLI diagnostics, never spawn errors (e.g. a non-executable CLI).
    const denied = /Permission denied \(os error 13\)/i.test(reason);
    if (built && (denied || /codex sandbox.*not supported on this operating system/i.test(reason))) {
      if (built.native) built = build(true);
      if (built.binPath) {
        const args = nativeCodexArgs(mode, cwd, env);
        // For a permission failure verify Codex itself can run inside the
        // selected policy before handing it any user input.
        const check = denied ? [bin, '--version'] : [probeTrue];
        const helperError = await sandboxProbeError(built.binPath, [...args, ...check], cwd, env);
        if (!helperError) return { bin: built.binPath, args: [...args, bin] };
        reason = `Codex probe: ${reason}\nNaron helper: ${helperError}`;
      }
    }
    const hint = built?.missingCompiler
      ? ' Install clang in Termux (`pkg install -y clang`) or update Codex in Settings → Accounts.'
      : built?.reason ? ' ' + built.reason : '';
    throw new Error(`Codex could not start the ${mode} sandbox on this Termux host.${hint}\n\n${reason}`);
  });
}
