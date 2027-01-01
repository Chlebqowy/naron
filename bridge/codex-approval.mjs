// Adapt app-server v2 to the same event stream used by exec.
export function approvalTurn({ send, ask, session, input }) {
  const request = (id, method, params) => send({ id, method, params });
  const edits = new Map();
  request(1, 'initialize', { clientInfo: { name: 'naron', version: '1' } });
  return ({ id, method, params: p, result, error }) => {
    if (method && id != null) {
      const edit = method === 'item/fileChange/requestApproval';
      if (!edit && method !== 'item/commandExecution/requestApproval') {
        send({ id, error: { code: -32601, message: 'Unsupported request' } });
        return;
      }
      ask(edit, edits.get(p.itemId) || p, allow =>
        send({ id, result: { decision: allow ? 'accept' : 'decline' } }));
      return;
    }
    if (error) return { type: 'turn.failed', error };
    if (id === 1) {
      send({ method: 'initialized' });
      const threadId = session.codexThreadId;
      request(2, threadId ? 'thread/resume' : 'thread/start', {
        threadId, cwd: session.cwd, sandbox: 'read-only', approvalPolicy: 'untrusted',
        approvalsReviewer: 'user', model: session.model === 'default' ? undefined : session.model,
      });
    } else if (id === 2) {
      if (result.approvalPolicy !== "untrusted" || result.sandbox?.type !== "readOnly" || result.approvalsReviewer !== "user") {
        throw new Error("Codex did not confirm read-only access and user approvals");
      }
      const threadId = result.thread.id;
      request(3, 'turn/start', { threadId, input });
      return { type: 'thread.started', thread_id: threadId };
    } else if (method === 'turn/completed') {
      return p.turn.status === 'completed' ? { type: 'turn.completed' }
        : { type: 'turn.failed', error: p.turn.error };
    } else if (method === 'item/started' || method === 'item/completed') {
      const i = p.item;
      if (i.type === 'fileChange') edits.set(i.id, i);
      const type = { agentMessage: 'agent_message', commandExecution: 'command_execution',
        fileChange: 'file_change', reasoning: 'reasoning' }[i.type];
      return { type: method.replace('/', '.'), item: { ...i, type,
        text: Array.isArray(i.text) ? i.text.join('') : i.text,
        aggregated_output: i.aggregatedOutput, exit_code: i.exitCode } };
    }
  };
}
