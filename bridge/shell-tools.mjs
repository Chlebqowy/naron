// What the Shell tab needs from the host: completion for the terminal composer and the
// project's build/test commands. Only reads names and small project files; nothing is run here.
// `tools/shell-tools-test.mjs` tests it. Acrux finds the same commands (`src/ui/tasks/`).
// APK build: server.mjs inlines this file, so keep every top-level name unique (`shellTools…`).
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

const SHELL_TOOLS_MAX_ITEMS = 40;
const SHELL_TOOLS_BUILTINS = ['alias', 'bg', 'cd', 'command', 'declare', 'echo', 'eval', 'exec', 'exit', 'export', 'fg', 'help',
  'history', 'jobs', 'kill', 'popd', 'printf', 'pushd', 'pwd', 'read', 'set', 'source', 'test', 'time', 'type', 'ulimit',
  'umask', 'unalias', 'unset', 'wait'];
/** Commands that run the command after them. */
const SHELL_TOOLS_PREFIXES = new Set(['sudo', 'doas', 'env', 'command', 'exec', 'nohup', 'time', 'nice', 'xargs', 'watch', 'then', 'do', 'else', '!']);
const SHELL_TOOLS_DIR_COMMANDS = new Set(['cd', 'pushd', 'rmdir']);
const SHELL_TOOLS_SUBCOMMANDS = {
  git: ['add', 'bisect', 'blame', 'branch', 'checkout', 'cherry-pick', 'clean', 'clone', 'commit', 'diff', 'fetch', 'grep', 'init',
    'log', 'merge', 'mv', 'pull', 'push', 'rebase', 'reflog', 'remote', 'reset', 'restore', 'revert', 'rm', 'show', 'stash',
    'status', 'submodule', 'switch', 'tag', 'worktree'],
  cargo: ['add', 'bench', 'build', 'check', 'clean', 'clippy', 'doc', 'fetch', 'fmt', 'install', 'new', 'publish', 'remove', 'run',
    'search', 'test', 'tree', 'uninstall', 'update'],
  npm: ['audit', 'ci', 'exec', 'init', 'install', 'link', 'list', 'outdated', 'publish', 'run', 'start', 'test', 'uninstall', 'update'],
  go: ['build', 'clean', 'doc', 'env', 'fmt', 'get', 'install', 'list', 'mod', 'run', 'test', 'tool', 'vet', 'work'],
  pkg: ['autoclean', 'files', 'install', 'list-all', 'list-installed', 'reinstall', 'search', 'show', 'uninstall', 'update', 'upgrade'],
};

/**
 * The word at the end of `line`: where it starts, its text without quoting, the open quote, and
 * what it can be. Naron completes at the end of the draft, so nothing after the word matters.
 */
export function shellToolsLastWord(line) {
  let start = 0;
  let value = '';
  let quote = '';
  let inWord = false;
  let words = []; // of the current simple command, assignments and prefixes left out
  let redirect = false;
  const finish = () => {
    if (!inWord) return;
    if (redirect) redirect = false;
    else if (words.length || (!/^[A-Za-z_]\w*=/.test(value) && !SHELL_TOOLS_PREFIXES.has(value))) words.push(value);
    inWord = false;
    value = '';
  };
  for (let i = 0; i < line.length; i++) {
    const c = line[i];
    if (quote) {
      if (c === quote) quote = '';
      else if (quote === '"' && c === '\\' && /["\\$`]/.test(line[i + 1] || '')) value += line[++i];
      else value += c;
      continue;
    }
    if (/\s/.test(c)) {
      finish();
      if (c === '\n') { words = []; redirect = false; }
      continue;
    }
    if (c === '#' && !inWord) return null; // a comment
    if ('|&;()'.includes(c)) { finish(); words = []; redirect = false; continue; }
    if (c === '<' || c === '>') { finish(); redirect = true; continue; }
    if (!inWord) { inWord = true; start = i; value = ''; }
    if (c === '"' || c === "'") quote = c;
    else if (c === '\\') value += line[++i] ?? '';
    else value += c;
  }
  if (!inWord) { start = line.length; value = ''; }
  return { start, value, quote, words, command: !redirect && words.length === 0, redirect };
}

/** `name` as the shell reads it back, inside the quote the user opened if there is one. */
function shellToolsQuote(name, quote) {
  if (quote === "'") return `'${name.replace(/'/g, "'\\''")}`;
  if (quote === '"') return `"${name.replace(/["\\$`]/g, '\\$&')}`;
  return name.replace(/[^\w@%+=:,./~\u0080-\uffff-]/g, '\\$&');
}

let shellToolsCommands = { path: null, at: 0, names: [] };

/** The programs on PATH, looked up again after 30 s. */
function shellToolsPrograms(searchPath) {
  if (shellToolsCommands.path === searchPath && Date.now() - shellToolsCommands.at < 30_000) return shellToolsCommands.names;
  const names = new Set(SHELL_TOOLS_BUILTINS);
  for (const dir of new Set(String(searchPath || '').split(path.delimiter).filter(Boolean))) {
    try {
      for (const entry of fs.readdirSync(dir, { withFileTypes: true })) if (!entry.isDirectory()) names.add(entry.name);
    } catch {}
  }
  shellToolsCommands = { path: searchPath, at: Date.now(), names: [...names].sort() };
  return shellToolsCommands.names;
}

/** Names that start with `typed`: as typed first, then in any case. */
function shellToolsMatch(names, typed, name = (x) => x) {
  const lower = typed.toLowerCase();
  const rank = (x) => (name(x).startsWith(typed) ? 0 : 1);
  return names.filter((x) => name(x).toLowerCase().startsWith(lower)).sort((a, b) => rank(a) - rank(b) || name(a).length - name(b).length || (name(a) < name(b) ? -1 : 1));
}

function shellToolsPaths(word, cwd, home, only) {
  const slash = word.value.lastIndexOf('/') + 1;
  const folder = word.value.slice(0, slash);
  const typed = word.value.slice(slash);
  const root = folder.startsWith('~/') && !word.quote ? path.join(home, folder.slice(2)) : path.resolve(cwd, folder || '.');
  let entries = [];
  try { entries = fs.readdirSync(root, { withFileTypes: true }); } catch { return []; }
  const shown = shellToolsMatch(entries.filter((e) => (typed.startsWith('.') || !e.name.startsWith('.')) && !/[\u0000-\u001f\u007f]/.test(e.name)), typed, (e) => e.name);
  const items = [];
  for (const entry of shown) {
    if (items.length >= SHELL_TOOLS_MAX_ITEMS) break;
    let stat = null;
    if (entry.isSymbolicLink() || only === 'program') { try { stat = fs.statSync(path.join(root, entry.name)); } catch { continue; } }
    const dir = stat ? stat.isDirectory() : entry.isDirectory();
    if (!dir && (only === 'dir' || (only === 'program' && !(stat.mode & 0o111)))) continue;
    const text = shellToolsQuote(folder + entry.name, word.quote);
    items.push({ label: entry.name + (dir ? '/' : ''), kind: dir ? 'folder' : 'file', insert: dir ? `${text}/` : `${text}${word.quote} ` });
  }
  return items;
}

/**
 * Completions for the word at the end of `line`: `{ start, items: [{ label, kind, insert }] }`.
 * `insert` replaces the line from byte `start` (UTF-8). `kind`: command, folder, file, variable, task.
 */
export function shellToolsComplete(line, { cwd, env = process.env, home = os.homedir() }) {
  const none = { start: 0, items: [] };
  if (typeof line !== 'string' || line.length > 4096) return none;
  const word = shellToolsLastWord(line);
  if (!word) return none;
  const names = (list, kind) => list.slice(0, SHELL_TOOLS_MAX_ITEMS).map((name) => ({ label: name, kind, insert: `${name} ` }));
  let items;
  let start = word.start;
  const variable = word.quote === "'" ? null : /\$([A-Za-z_]\w*)?$/.exec(line.slice(word.start));
  if (variable) {
    start += variable.index;
    items = shellToolsMatch(Object.keys(env).sort(), variable[1] || '').slice(0, SHELL_TOOLS_MAX_ITEMS)
      .map((name) => ({ label: `$${name}`, kind: 'variable', insert: `$${name}` }));
  } else if (word.command && !word.value.includes('/')) {
    // An empty draft would list every program there is.
    items = word.value ? names(shellToolsMatch(shellToolsPrograms(env.PATH), word.value), 'command') : [];
  } else if (word.value.startsWith('-')) {
    items = [];
  } else {
    const program = word.words[0];
    const only = word.command ? 'program' : !word.redirect && SHELL_TOOLS_DIR_COMMANDS.has(program) ? 'dir' : '';
    let known = [];
    if (!word.redirect && word.words.length === 1 && Object.hasOwn(SHELL_TOOLS_SUBCOMMANDS, program)) known = SHELL_TOOLS_SUBCOMMANDS[program];
    if (!word.redirect && word.words.length === 2 && word.words[1] === 'run' && ['npm', 'pnpm', 'yarn', 'bun'].includes(program)) {
      try { known = Object.keys(JSON.parse(fs.readFileSync(path.join(cwd, 'package.json'), 'utf8')).scripts || {}); } catch {}
    }
    items = names(shellToolsMatch(known, word.value), 'command');
    if (!items.length) items = shellToolsPaths(word, cwd, home, only);
  }
  return { start: Buffer.byteLength(line.slice(0, start)), items };
}

/** The folder the shell under PTY helper `pid` is in, on Linux and Termux. */
export function shellToolsFolder(pid, childPid = null) {
  try {
    const target = childPid || fs.readFileSync(`/proc/${pid}/task/${pid}/children`, 'utf8').trim().split(' ')[0];
    return target ? fs.readlinkSync(`/proc/${target}/cwd`) : '';
  } catch {
    return '';
  }
}

// ---- build and test commands ----
/** The project's own list, which the agent keeps up to date: `{ "test": "cargo test" }`. */
export const SHELL_TOOLS_TASK_FILE = '.agents/tasks.json';
const SHELL_TOOLS_TASK_ORDER = ['build', 'run', 'test'];

function shellToolsText(dir, name) {
  const file = path.join(dir, name);
  try {
    if (fs.statSync(file).size > 1024 * 1024) return null;
    return fs.readFileSync(file, 'utf8');
  } catch {
    return null;
  }
}

/** Commands of the tools whose files are in `dir`; the first tool to offer a name keeps it. */
function shellToolsDetect(dir) {
  const tasks = new Map();
  const offer = (name, command) => { if (!tasks.has(name)) tasks.set(name, command); };
  const has = (name) => fs.existsSync(path.join(dir, name));
  const cargo = shellToolsText(dir, 'Cargo.toml');
  if (cargo !== null) {
    offer('build', 'cargo build');
    offer('test', 'cargo test');
    if (has('src/main.rs') || has('src/bin') || /^\s*\[\[bin\]\]/m.test(cargo) || !/^\s*\[package\]/m.test(cargo)) offer('run', 'cargo run');
  }
  const pkg = shellToolsText(dir, 'package.json');
  if (pkg !== null) {
    let scripts = {};
    try { scripts = JSON.parse(pkg).scripts || {}; } catch {}
    const manager = has('pnpm-lock.yaml') ? 'pnpm' : has('yarn.lock') ? 'yarn' : has('bun.lock') || has('bun.lockb') ? 'bun' : 'npm';
    for (const [task, names] of [['build', ['build', 'compile']], ['run', ['dev', 'start', 'serve']], ['test', ['test']]]) {
      const script = names.find((name) => typeof scripts[name] === 'string' && !scripts[name].includes('no test specified'));
      if (script) offer(task, `${manager} run ${script}`);
    }
  }
  if (has('go.mod')) {
    offer('build', 'go build ./...');
    offer('test', 'go test ./...');
    if (has('main.go')) offer('run', 'go run .');
  }
  if (has('gradlew')) {
    const scripts = ['build.gradle', 'build.gradle.kts', 'app/build.gradle', 'app/build.gradle.kts'].map((name) => shellToolsText(dir, name) || '').join('\n');
    const android = scripts.includes('com.android.application');
    offer('build', `./gradlew ${android ? 'assembleDebug' : 'build'}`);
    if (android) offer('run', './gradlew installDebug');
    offer('test', './gradlew test');
  }
  let names = [];
  try { names = fs.readdirSync(dir); } catch {}
  if (names.some((name) => /\.(sln|slnx|csproj|fsproj)$/.test(name))) {
    offer('build', 'dotnet build');
    offer('test', 'dotnet test');
    if (names.some((name) => /\.(csproj|fsproj)$/.test(name))) offer('run', 'dotnet run');
  }
  const zig = shellToolsText(dir, 'build.zig');
  if (zig !== null) {
    offer('build', 'zig build');
    for (const step of ['run', 'test']) if (zig.includes(`step("${step}"`)) offer(step, `zig build ${step}`);
  }
  if (has('CMakeLists.txt')) {
    offer('build', 'cmake -S . -B build && cmake --build build');
    offer('test', 'ctest --test-dir build --output-on-failure');
  }
  const python = ['.venv', 'venv'].map((venv) => `${venv}/bin/python`).find(has) || 'python3';
  const main = ['main.py', 'app.py', '__main__.py'].find(has);
  if (main || ['pyproject.toml', 'setup.py', 'requirements.txt', 'manage.py'].some(has)) {
    if (has('manage.py')) {
      offer('run', `${python} manage.py runserver`);
      offer('test', `${python} manage.py test`);
    }
    if (['pyproject.toml', 'requirements.txt', 'requirements-dev.txt', 'pytest.ini', 'tox.ini'].some((name) => (shellToolsText(dir, name) || '').includes('pytest'))) offer('test', `${python} -m pytest`);
    else if (has('tests')) offer('test', `${python} -m unittest discover tests`);
    if (main) offer('run', `${python} ${main}`);
  }
  for (const [tool, files] of [['just', ['justfile', 'Justfile', '.justfile']], ['make', ['GNUmakefile', 'makefile', 'Makefile']]]) {
    const text = files.map((name) => shellToolsText(dir, name)).find((t) => t !== null);
    if (text === undefined) continue;
    const targets = new Set(text.split('\n').filter((line) => /^[^\s#.][^:]*:(?!=)/.test(line)).flatMap((line) => line.slice(0, line.indexOf(':')).split(/\s+/)).map((name) => name.replace(/^@/, '')));
    for (const [task, wanted] of [['build', ['build', 'all', 'compile']], ['run', ['run', 'dev', 'start', 'serve']], ['test', ['test', 'tests', 'check']]]) {
      const target = wanted.find((name) => targets.has(name));
      if (target) offer(task, `${tool} ${target}`);
    }
    if (tool === 'make') offer('build', 'make');
  }
  return tasks;
}

/**
 * Build, run, test and the project's own commands, for the nearest project at or above `cwd`
 * (below the home folder): `{ dir, name, file, error, tasks: [{ name, command, own }] }`. The
 * task file's commands win; `null` there hides a detected one.
 */
export function shellToolsTasks(cwd, home = os.homedir()) {
  const start = path.resolve(cwd || home);
  for (let dir = start; dir !== home && path.dirname(dir) !== dir; dir = path.dirname(dir)) {
    const tasks = shellToolsDetect(dir);
    const own = new Set();
    let error = '';
    const text = shellToolsText(dir, SHELL_TOOLS_TASK_FILE);
    if (text !== null) {
      try {
        const listed = JSON.parse(text);
        if (!listed || typeof listed !== 'object' || Array.isArray(listed)) throw new Error('not an object');
        for (const [name, command] of Object.entries(listed)) {
          if (command === null) { tasks.delete(name); continue; }
          // One line each: the command is typed into a shell, so a control character would act there.
          if (!/^[\w][\w .:+-]{0,39}$/.test(name) || typeof command !== 'string' || !command.trim() || command.length > 2000 || /[\u0000-\u001f\u007f-\u009f]/.test(command)) {
            error = `"${String(name).slice(0, 40)}" is not a one-line command`;
            continue;
          }
          tasks.set(name, command.trim());
          own.add(name);
        }
      } catch (e) {
        error = `${SHELL_TOOLS_TASK_FILE}: ${e.message}`;
      }
    } else if (!tasks.size) {
      continue;
    }
    const place = (name) => { const i = SHELL_TOOLS_TASK_ORDER.indexOf(name); return i < 0 ? SHELL_TOOLS_TASK_ORDER.length : i; };
    const list = [...tasks].sort((a, b) => place(a[0]) - place(b[0])).slice(0, 30).map(([name, command]) => ({ name, command, own: own.has(name) }));
    return { dir, name: path.basename(dir), file: path.join(dir, SHELL_TOOLS_TASK_FILE), error, tasks: list };
  }
  return { dir: start, name: path.basename(start), file: path.join(start, SHELL_TOOLS_TASK_FILE), error: '', tasks: [] };
}
