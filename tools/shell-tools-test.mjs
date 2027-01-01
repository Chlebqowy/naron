// Tests bridge/shell-tools.mjs: the terminal composer's completion and the project commands.
//   node tools/shell-tools-test.mjs
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import net from 'node:net';
import path from 'node:path';
import { spawn, spawnSync } from 'node:child_process';
import { shellToolsComplete, shellToolsFolder, shellToolsLastWord, shellToolsTasks } from '../bridge/shell-tools.mjs';

let failures = 0;
const step = async (name, fn) => {
  try { await fn(); console.log(`ok   ${name}`); }
  catch (e) { failures++; console.log(`FAIL ${name}\n     ${e.stack || e.message}`); }
};
const root = fs.mkdtempSync(path.join(os.tmpdir(), 'naron-shell-tools-'));
const put = (name, text = '', mode) => {
  const file = path.join(root, name);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, text);
  if (mode) fs.chmodSync(file, mode);
  return file;
};
try {
  put('bin/frobnicate', '#!/bin/sh\n', 0o755);
  put('work/My File.txt');
  put('work/über.txt');
  put('work/.hidden');
  put('work/go.sh', '', 0o755);
  put('work/src/main.rs');
  put("work/it's");

  await step('naron-run starts Linux programs the way Termux needs', () => {
    if (process.platform !== 'linux') return;
    const source = fs.readFileSync(new URL('../bridge/server.mjs', import.meta.url), 'utf8');
    const template = source.match(/^const NARON_SHELL_RC = (`[\s\S]*?^`);/m)[1];
    const rc = new Function(`return ${template}`)();
    const functions = rc.slice(rc.indexOf('_naron_elf() {'), rc.indexOf('_naron_shell_started()'));
    const prefix = path.join(root, 'usr');
    const loader = process.arch === 'arm64' ? 'ld-linux-aarch64.so.1' : 'ld-linux-x86-64.so.2';
    put('installer/install-claude.sh', `mkdir -p '${prefix}/glibc/lib' '${prefix}/libexec/proot' && touch '${prefix}/glibc/lib/${loader}' '${prefix}/glibc/lib/libgcc_s.so.1' && cp /bin/true '${prefix}/libexec/proot/loader'\n`);
    put('usr/bin/proot', '#!/bin/bash\necho "bind ${2##*:}"\nshift 2\nexec "$@"\n', 0o755);
    const run = (args, input = '') => spawnSync('bash', ['-c', `${functions}\nOSTYPE=linux-android\nnaron-run "$@"`, 'bash', ...args],
      { cwd: path.join(root, 'work'), input, encoding: 'utf8', env: { ...process.env, PREFIX: prefix, TMPDIR: root, _naron_bridge: path.join(root, 'installer') } });
    const program = put('work/My echo');
    fs.copyFileSync(fs.realpathSync('/bin/echo'), program);
    fs.chmodSync(program, 0o644);
    assert.equal(run(['My echo', 'hi'], 'n\n').status, 1, 'nothing is installed without a yes');
    const first = run(['My echo', 'a b', '$c'], 'y\n');
    assert.match(first.stdout, /^bind \/lib.*\na b \$c\n$/, first.stderr);
    assert.deepEqual(fs.readdirSync(path.join(root, 'naron-run')), [], 'the copy is removed');
    put('work/script', '#!/usr/bin/env -S bash -e\r\necho "script $1"; exit 7\n');
    const script = run(['script', 'x y']);
    assert.deepEqual([script.stdout, script.status], ['script x y\n', 7]);
    put('work/odd', '#!/opt/no-such-shell\n');
    assert.equal(run(['odd']).status, 127);
    put('work/text', 'hello');
    assert.equal(run(['text']).status, 126);
    const bytes = fs.readFileSync(program);
    bytes.writeUInt16LE(243, 18);
    fs.writeFileSync(path.join(root, 'work/riscv'), bytes);
    assert.match(run(['riscv']).stderr, /built for riscv64/);
    fs.writeFileSync(path.join(root, 'work/cut'), bytes.subarray(0, 30));
    assert.match(run(['cut']).stderr, /damaged/);
    for (const name of ['My echo', 'script', 'odd', 'text', 'riscv', 'cut']) fs.rmSync(path.join(root, 'work', name));
  });

  const cwd = path.join(root, 'work');
  const env = { PATH: path.join(root, 'bin'), FROB_HOME: '/x' };
  const complete = (line) => {
    const { start, items } = shellToolsComplete(line, { cwd, env, home: root });
    const bytes = Buffer.from(line);
    return items.map((item) => bytes.subarray(0, start).toString() + item.insert);
  };

  await step('commands, also after operators, assignments and sudo', () => {
    assert.deepEqual(complete('frob'), ['frobnicate ']);
    assert.deepEqual(complete('ls | frob'), ['ls | frobnicate ']);
    assert.deepEqual(complete('A=1 sudo frob'), ['A=1 sudo frobnicate ']);
    assert.deepEqual(complete('exp'), ['export ']);
    assert.deepEqual(complete(''), []);
    assert.deepEqual(complete('# frob'), []);
    assert.deepEqual(complete('git chec'), ['git checkout ']);
  });

  await step('paths are escaped the way they were started', () => {
    assert.deepEqual(complete('cat My'), ['cat My\\ File.txt ']);
    assert.deepEqual(complete('cat "My'), ['cat "My File.txt" ']);
    assert.deepEqual(complete("cat 'My F"), ["cat 'My File.txt' "]);
    assert.deepEqual(complete('cat it'), ["cat it\\'s "]);
    assert.deepEqual(complete('cat my\\ f'), ['cat My\\ File.txt ']);
    assert.deepEqual(complete('echo ü > üb'), ['echo ü > über.txt '], 'start counts bytes');
    assert.deepEqual(complete('cat src/m'), ['cat src/main.rs ']);
    assert.deepEqual(complete('cat ~/work/sr'), ['cat ~/work/src/']);
    assert.deepEqual(complete('cat .h'), ['cat .hidden ']);
    assert.ok(!complete('cat ').some((line) => line.includes('.hidden')));
  });

  await step('only what fits: folders for cd, programs for ./, variables after $', () => {
    assert.deepEqual(complete('cd '), ['cd src/']);
    assert.deepEqual(complete('./g'), ['./go.sh ']);
    assert.deepEqual(complete('./My'), []);
    assert.deepEqual(complete('echo "$FROB'), ['echo "$FROB_HOME']);
    assert.equal(shellToolsLastWord("echo '$FR").quote, "'");
  });

  await step('commands of a project are detected, the task file wins', () => {
    put('proj/Cargo.toml', '[package]\nname = "x"\n');
    put('proj/src/lib.rs');
    const from = path.join(root, 'proj', 'src');
    let found = shellToolsTasks(from, root);
    assert.equal(found.dir, path.join(root, 'proj'));
    assert.deepEqual(found.tasks.map((t) => `${t.name}: ${t.command}`), ['build: cargo build', 'test: cargo test']);
    put('proj/.agents/tasks.json', JSON.stringify({ lint: 'cargo clippy', test: 'cargo test --workspace', build: null, evil: 'a\nb' }));
    found = shellToolsTasks(from, root);
    assert.deepEqual(found.tasks, [
      { name: 'test', command: 'cargo test --workspace', own: true },
      { name: 'lint', command: 'cargo clippy', own: true },
    ]);
    assert.match(found.error, /evil/);
    put('proj/.agents/tasks.json', '{ nope');
    found = shellToolsTasks(from, root);
    assert.equal(found.tasks.length, 2, 'a broken file leaves the detected ones');
    assert.match(found.error, /tasks\.json/);
  });

  await step('scripts, makefiles and folders without a project', () => {
    put('web/package.json', JSON.stringify({ scripts: { dev: 'vite', test: 'echo "Error: no test specified" && exit 1' } }));
    put('web/pnpm-lock.yaml');
    assert.deepEqual(shellToolsTasks(path.join(root, 'web'), root).tasks.map((t) => t.command), ['pnpm run dev']);
    put('mk/Makefile', 'V := 1\nall: x\n\tcc\ncheck:\n\t./t\n');
    assert.deepEqual(shellToolsTasks(path.join(root, 'mk'), root).tasks.map((t) => t.command), ['make all', 'make check']);
    assert.deepEqual(shellToolsTasks(cwd, root).tasks, []);
    put('Cargo.toml', '[workspace]\n');
    assert.deepEqual(shellToolsTasks(cwd, root).tasks, [], 'the home folder is not a project');
  });

  if (process.platform === 'linux') {
    await step('the folder a PTY shell moved to', async () => {
      const helper = path.join(path.dirname(new URL(import.meta.url).pathname), '..', 'bridge', 'pty-helper.py');
      const proc = spawn('python3', [helper, 'sh', '-c', `cd '${cwd}' && echo ready && sleep 20`], { env: { PATH: process.env.PATH, NARON_CWD: '/' } });
      try {
        await new Promise((resolve, reject) => { proc.stdout.once('data', resolve); proc.once('error', reject); });
        assert.equal(shellToolsFolder(proc.pid), fs.realpathSync(cwd));
        assert.equal(shellToolsFolder(2 ** 30), '');
      } finally { proc.kill(); }
    });

    await step('a real bridge completes in the folder its shell is in', async () => {
      const bridge = path.join(path.dirname(new URL(import.meta.url).pathname), '..', 'bridge');
      const port = await new Promise((resolve) => {
        const probe = net.createServer().listen(0, '127.0.0.1', () => { const { port } = probe.address(); probe.close(() => resolve(port)); });
      });
      const missing = path.join(root, 'missing');
      const server = spawn(process.execPath, [path.join(bridge, 'server.mjs'), '--host', '127.0.0.1', '--port', String(port), '--workspace', root], {
        cwd: bridge,
        stdio: 'ignore',
        env: { PATH: '/usr/bin:/bin', SHELL: '/bin/bash', HOME: root, XDG_CONFIG_HOME: path.join(root, '.config'), XDG_DATA_HOME: path.join(root, '.local/share'),
          XDG_STATE_HOME: path.join(root, '.local/state'), AGY_BIN: missing, CLAUDE_BIN: missing, CODEX_BIN: missing, KIMI_BIN: missing, NARON_NO_UPDATE_CHECK: '1' },
      });
      const sockets = [];
      const open = async (route) => {
        const ws = new WebSocket(`ws://127.0.0.1:${port}${route}`);
        sockets.push(ws);
        const seen = [];
        ws.addEventListener('message', ({ data }) => seen.push(JSON.parse(data)));
        await new Promise((resolve, reject) => { ws.addEventListener('open', resolve); ws.addEventListener('error', reject); });
        const until = async (find) => {
          for (let i = 0; i < 100; i++) {
            const hit = seen.find(find);
            if (hit) return hit;
            await new Promise((r) => setTimeout(r, 100));
          }
          throw new Error(`no answer in ${JSON.stringify(seen).slice(0, 400)}`);
        };
        return { send: (msg) => ws.send(JSON.stringify(msg)), until, seen };
      };
      try {
        for (let i = 0; ; i++) {
          try { if ((await fetch(`http://127.0.0.1:${port}/health`)).ok) break; } catch {}
          if (i === 250) throw new Error('bridge did not start'); // a cold start on a busy computer
          await new Promise((r) => setTimeout(r, 100));
        }
        const main = await open('/ws');
        const hello = await main.until((m) => m.type === 'bridge:hello');
        assert.ok(hello.features.includes('tasks') && hello.features.includes('shellComplete'));
        const shell = await open(`/ws/tui?cmd=shell&shellId=x1&cwd=${encodeURIComponent(root)}`);
        const text = () => shell.seen.filter((m) => m.type === 'tui:output').map((m) => Buffer.from(m.data, 'base64').toString()).join('');
        await shell.until(() => text().includes('\x1b]133;A'));
        shell.send({ type: 'input', data: 'cd work && echo mo""ved\r' });
        await shell.until(() => text().includes('moved'));
        main.send({ type: 'shell:complete', reqId: 7, line: 'cat My', shellId: 'x1', cwd: root });
        const reply = await main.until((m) => m.reqId === 7);
        assert.deepEqual([reply.type, reply.start, reply.items.map((i) => i.insert)], ['shell:complete', 4, ['My\\ File.txt ']]);
        main.send({ type: 'tasks:list', reqId: 8, cwd: path.join(root, 'mk') });
        assert.deepEqual((await main.until((m) => m.reqId === 8)).tasks.map((t) => t.name), ['build', 'test']);
        shell.send({ type: 'input', data: 'cd ../mk && echo in_""mk\r' });
        await shell.until(() => text().includes('in_mk'));
        main.send({ type: 'tasks:list', reqId: 9, cwd: root, shellId: 'x1' });
        const shellTasks = await main.until((m) => m.reqId === 9);
        assert.deepEqual([shellTasks.name, shellTasks.tasks.map((t) => t.name)], ['mk', ['build', 'test']]);
      } finally {
        for (const ws of sockets) ws.close();
        server.kill();
        await new Promise((resolve) => (server.exitCode === null ? server.once('exit', resolve) : resolve()));
      }
    });
  }
} finally {
  fs.rmSync(root, { recursive: true, force: true });
}
if (failures) process.exit(1);
