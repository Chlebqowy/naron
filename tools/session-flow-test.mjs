// Tests bridge/session-flow.mjs: the pause handoffs and checkpoint, the pickup prompts, resend and the
// resume rules for interrupted turns. No bridge or agent runs.
//   node tools/session-flow-test.mjs
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import assert from 'node:assert/strict';
import {
  flowHandoffTarget, flowHandoffComplete, flowSummarize, flowRenderPause, flowLoadState, flowSaveState, flowWritePause, flowResumePrompt,
  flowBeginTurn, flowSeen, flowWaiting, flowCutOff, flowEndTurn, flowUndelivered, flowIsProcessExit, flowResumeDecision,
  flowHandoffPrompt, flowPickupPrompt, flowContinuePrompt,
} from '../bridge/session-flow.mjs';

const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'naron-flow-'));
let failures = 0;
const step = (name, fn) => {
  try { fn(); console.log(`ok   ${name}`); } catch (e) { failures++; console.log(`FAIL ${name}\n     ${e.stack || e.message}`); }
};

const events = [
  { ts: 1, update: { sessionUpdate: 'user_message', content: { text: 'fix the build' } } },
  { ts: 2, update: { sessionUpdate: 'agent_message_chunk', content: { text: 'Looking ' } } },
  { ts: 3, update: { sessionUpdate: 'agent_message_chunk', content: { text: 'now.' } } },
  { ts: 4, update: { sessionUpdate: 'tool_call', title: 'Bash', status: 'in_progress' } },
  { ts: 5, update: { sessionUpdate: 'plan', entries: [{ content: 'Find the error', status: 'completed' }, { content: 'Fix it', status: 'in_progress' }] } },
];

try {
  step('flowSummarize keeps recent messages, steps and tools', () => {
    const s = flowSummarize(events);
    assert.deepEqual(s.recent, [{ role: 'user', text: 'fix the build' }, { role: 'assistant', text: 'Looking now.' }]);
    assert.equal(s.steps.length, 2);
    assert.deepEqual(s.tools, [{ title: 'Bash', status: 'in_progress' }]);
    assert.deepEqual(flowSummarize(null), { recent: [], steps: [], tools: [] });
  });

  step('flowRenderPause lists steps, tools, queued texts and context', () => {
    const md = flowRenderPause('2026-01-01 00:00:00', { id: 'claude-1', backend: 'claude', cwd: '/w', queued: ['next'], ...flowSummarize(events) });
    for (const part of ['claude-1', '[x] Find the error', '[-] Fix it', '`Bash`', '- next', '**user:** fix the build']) assert.ok(md.includes(part), part);
  });

  step('flowWritePause writes one handoff per session and never overwrites', () => {
    const handoffs = path.join(dir, 'handoffs');
    const now = new Date('2026-01-01T10:00:00Z');
    const a = flowWritePause(handoffs, [{ id: 'a', backend: 'agy', cwd: '/w' }, { id: 'b', backend: 'claude', cwd: '/w', queued: ['q'] }], now);
    const b = flowWritePause(handoffs, [{ id: 'c', backend: 'codex', cwd: '/w' }], now);
    const files = [...a.sessions, ...b.sessions].map((s) => s.handoff);
    assert.equal(new Set(files).size, 3);
    assert.ok(files.every((f) => fs.existsSync(f) && f.endsWith('-naron-paused.md')));
    assert.deepEqual(a.sessions[1].queued, ['q']);
  });

  step('the state file round-trips and survives garbage', () => {
    const file = path.join(dir, 'state', 'session-flow.json');
    assert.deepEqual(flowLoadState(file), { autoresume: false, pause: null });
    const pause = { savedAt: 'x', sessions: [{ id: 'a', handoff: '/h.md', queued: [] }] };
    flowSaveState(file, { autoresume: true, pause });
    assert.deepEqual(flowLoadState(file), { autoresume: true, pause });
    fs.writeFileSync(file, '{nope');
    assert.deepEqual(flowLoadState(file), { autoresume: false, pause: null });
  });

  step('flowResumePrompt picks the handoff up, or just resumes', () => {
    assert.ok(flowResumePrompt('/h.md').startsWith('/pickup /h.md Resume the paused work'));
    assert.ok(!flowResumePrompt('').startsWith('/'));
  });

  step('a prompt the agent never saw stays for /resend; Stop and a seen prompt clear it', () => {
    const s = {};
    flowBeginTurn(s, 'one');
    assert.deepEqual(flowUndelivered(s), ['one']);
    flowEndTurn(s, 'error');
    assert.deepEqual(flowUndelivered(s), ['one']);
    flowBeginTurn(s, 'two');
    flowEndTurn(s, 'error');
    assert.deepEqual(flowUndelivered(s), ['one', 'two']);
    flowBeginTurn(s, 'one\n\ntwo', { resend: true });
    assert.deepEqual(flowUndelivered(s), ['one\n\ntwo']);
    assert.equal(flowSeen(s), true);
    assert.equal(flowSeen(s), false);
    assert.deepEqual(flowUndelivered(s), []);
    flowEndTurn(s, 'error');
    assert.equal(s.flow, undefined);
    flowBeginTurn(s, 'three');
    flowEndTurn(s, 'cancelled');
    assert.deepEqual(flowUndelivered(s), []);
  });

  step('process exits are told from errors the agent reported', () => {
    assert.ok(flowIsProcessExit('claude exited with code 1'));
    assert.ok(flowIsProcessExit('agy acp exited (SIGKILL)'));
    assert.ok(!flowIsProcessExit('Usage limit reached for claude. It resets at 5pm'));
    assert.ok(!flowIsProcessExit('Claude Code isn\'t signed in. Use /login (claude exited with code 1)'));
    assert.ok(!flowIsProcessExit(''));
  });

  step('resume rules: never an unseen prompt, a waiting turn, a second resume, a limit or a pause', () => {
    const ctx = { autoresume: true, cwdExists: true, limited: false, paused: false };
    const turn = { seen: true, waiting: false, resumes: 0 };
    assert.equal(flowResumeDecision(turn, ctx).ok, true);
    assert.equal(flowResumeDecision(null, ctx).ok, false);
    assert.equal(flowResumeDecision({ ...turn, seen: false }, ctx).ok, false);
    assert.equal(flowResumeDecision({ ...turn, waiting: true }, ctx).ok, false);
    assert.equal(flowResumeDecision({ ...turn, resumes: 1 }, ctx).ok, false);
    assert.equal(flowResumeDecision(turn, { ...ctx, cwdExists: false }).ok, false);
    assert.equal(flowResumeDecision(turn, { ...ctx, limited: true }).ok, false);
    assert.equal(flowResumeDecision(turn, { ...ctx, paused: true }).ok, false);
    assert.equal(flowResumeDecision(turn, { ...ctx, autoresume: false }).ok, false);
    const phone = { ...ctx, phoneCrash: true, autoresume: false };
    assert.equal(flowResumeDecision(turn, phone).ok, true);
    for (const change of [{ waiting: true }, { seen: false }, { resumes: 1 }]) {
      assert.equal(flowResumeDecision({ ...turn, ...change }, phone).ok, false);
    }
    for (const change of [{ paused: true }, { limited: true }, { cwdExists: false }]) {
      assert.equal(flowResumeDecision(turn, { ...phone, ...change }).ok, false);
    }
    // a restart the user asked for continues the turn whatever the setting says, but not past the other rules
    const cut = { ...turn, cutOff: true };
    assert.equal(flowResumeDecision(cut, { ...ctx, autoresume: false }).ok, true);
    assert.equal(flowResumeDecision(cut, { ...ctx, autoresume: false, limited: true }).ok, false);
    assert.equal(flowResumeDecision({ ...cut, waiting: true }, ctx).ok, false);
  });

  step('the turn record: waiting, cut-off and a continued turn count their resumes', () => {
    const s = {};
    flowBeginTurn(s, 'go');
    assert.equal(flowWaiting(s, true), true);
    assert.equal(flowWaiting(s, true), false);
    assert.equal(flowCutOff(s), true);
    const ended = flowEndTurn(s, 'done');
    assert.equal(ended.waiting && ended.cutOff, true);
    assert.equal(s.flow, undefined);
    flowBeginTurn(s, flowContinuePrompt(), { auto: true, resumes: 1 });
    assert.equal(s.flow.turn.resumes, 1);
    assert.equal(flowUndelivered(s).length, 0);
  });

  step('a rollover handoff is one unique file, and only a finished, sound one counts', () => {
    const handoffs = path.join(dir, 'rollover');
    const a = flowHandoffTarget(handoffs);
    const b = flowHandoffTarget(handoffs);
    assert.notEqual(a, b);
    assert.match(path.basename(a), /^naron-[0-9a-f]{16}\.md$/);
    assert.ok(!fs.existsSync(a));
    assert.equal(flowHandoffComplete(a, 'end_turn'), false); // never written
    fs.writeFileSync(path.join(handoffs, 'other.md'), 'another conversation');
    assert.equal(flowHandoffComplete(a, 'end_turn'), false); // someone else's file doesn't count
    fs.writeFileSync(a, '  \n');
    assert.equal(flowHandoffComplete(a, 'end_turn'), false); // blank
    fs.writeFileSync(a, 'context');
    for (const reason of ['error', 'cancelled', 'max_tokens', 'refusal', undefined]) assert.equal(flowHandoffComplete(a, reason), false, String(reason));
    assert.equal(flowHandoffComplete(a, 'end_turn'), true);
    fs.writeFileSync(a, Buffer.from([0xff, 0xfe, 0x41])); // not UTF-8
    assert.equal(flowHandoffComplete(a, 'end_turn'), false);
    fs.writeFileSync(a, Buffer.alloc(2 * 1024 * 1024 + 1, 0x61)); // over the limit
    assert.equal(flowHandoffComplete(a, 'end_turn'), false);
    fs.rmSync(a);
    fs.symlinkSync(path.join(handoffs, 'other.md'), a); // a symlink, even to a good file
    assert.equal(flowHandoffComplete(a, 'end_turn'), false);
    assert.equal(flowHandoffTarget(path.join(dir, 'rollover', 'other.md', 'x')), null); // can't make the folder
  });

  step('rollover prompts follow Acrux', () => {
    assert.equal(flowHandoffPrompt('/h.md'), '/handoff Write the complete handoff to this exact Markdown file: /h.md');
    assert.equal(flowPickupPrompt('/h.md'), '/pickup /h.md');
  });
} finally {
  fs.rmSync(dir, { recursive: true, force: true });
}
if (failures) process.exit(1);
console.log('all passed');
