import assert from 'node:assert/strict';
import { approvalTurn } from '../bridge/codex-approval.mjs';
const sent = [];
let decide;
const handle = approvalTurn({ session: { codexThreadId: 'old' }, input: [],
  send: m => sent.push(m), ask: (_, __, cb) => { decide = cb; } });
handle({ id: 1 });
assert.equal(sent.at(-1).method, 'thread/resume');
assert.throws(() => handle({ id: 2, result: {} }), /confirm/);
assert.equal(sent.length, 3);
handle({ id: 2, result: { thread: { id: 'old' }, sandbox: { type: 'readOnly' },
  approvalPolicy: 'untrusted', approvalsReviewer: 'user' } });
for (const kind of ['fileChange', 'commandExecution']) {
  const count = sent.length;
  handle({ method: `item/${kind}/requestApproval`, id: 9, params: { command: 'cat a > b' } });
  assert.equal(sent.length, count);
  decide(false);
  assert.equal(sent.at(-1).result.decision, 'decline');
}
