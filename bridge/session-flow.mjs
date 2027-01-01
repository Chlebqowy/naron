// Session flow: pause and unpause of all work, resend, rollover handoffs and the resume of turns
// an interruption cut off. It is the bridge side of Acrux's `/pause`, `/unpause`, `/resend`,
// `/rollover` and Autoresume (`src/orbit/checkpoint.rs`, `engine.rs`). The helpers hold no bridge
// state, so `tools/session-flow-test.mjs` can run them without a bridge or an agent.
// APK build: server.mjs inlines this file, so keep every top-level name unique (`flow…`).
import fs from 'node:fs';
import os from 'node:os';
import crypto from 'node:crypto';
import path from 'node:path';

const FLOW_RECENT_EVENTS = 8;
const FLOW_SNIPPET_CHARS = 600;

/** Where `/handoff` writes and `/pickup` reads, on the machine that runs the agent (as on Acrux). */
export function flowHandoffDir(home = os.homedir()) {
  return path.join(home, '.gemini', 'handoffs');
}

/** The most a handoff may weigh; a longer file is not read into the fresh session's prompt. */
const FLOW_HANDOFF_MAX_BYTES = 2 * 1024 * 1024;

/**
 * One unique, unpredictable file for a rollover's handoff, so it can never be another conversation's
 * (Acrux `handoff_target`). Null if the directory can't be made or the name is somehow taken.
 */
export function flowHandoffTarget(dir = flowHandoffDir()) {
  try {
    fs.mkdirSync(dir, { recursive: true });
    const file = path.join(dir, `naron-${crypto.randomBytes(8).toString('hex')}.md`);
    if (fs.lstatSync(file, { throwIfNoEntry: false })) return null;
    return file;
  } catch {
    return null;
  }
}

/**
 * Whether the turn that was to write `file` ended normally and wrote it (Acrux `complete_handoff`):
 * the stop reason is a normal finish, and the exact path is a regular file (not a symlink), not empty,
 * within the size limit, readable, UTF-8 and not blank. Anything an agent returns for a normal finish
 * is `end_turn` (ACP and the Claude, Codex and Local workers alike); `max_tokens`, `refusal`,
 * `cancelled` and `error` are not.
 */
export function flowHandoffComplete(file, stopReason) {
  if (!['end_turn', 'success', 'stop'].includes(String(stopReason))) return false;
  try {
    const stat = fs.lstatSync(file);
    if (!stat.isFile() || stat.size === 0 || stat.size > FLOW_HANDOFF_MAX_BYTES) return false;
    const text = new TextDecoder('utf-8', { fatal: true }).decode(fs.readFileSync(file));
    return text.trim().length > 0;
  } catch {
    return false;
  }
}

/** What the transcript says about the session, for the pause handoff. */
export function flowSummarize(events) {
  const recent = [];
  let steps = [];
  const tools = [];
  let reply = '';
  const flushReply = () => {
    if (reply.trim()) recent.push({ role: 'assistant', text: reply.trim().slice(0, FLOW_SNIPPET_CHARS) });
    reply = '';
  };
  for (const event of Array.isArray(events) ? events : []) {
    const update = event?.update;
    switch (update?.sessionUpdate) {
      case 'user_message':
        flushReply();
        recent.push({ role: 'user', text: String(update.content?.text ?? '') });
        break;
      case 'agent_message_chunk':
        reply += String(update.content?.text ?? '');
        break;
      case 'plan':
        if (Array.isArray(update.entries)) steps = update.entries.map((e) => ({ content: String(e.content ?? ''), status: String(e.status ?? 'pending') }));
        break;
      case 'tool_call':
        tools.push({ title: String(update.title ?? 'tool'), status: String(update.status ?? '') });
        break;
      default:
    }
  }
  flushReply();
  return { recent: recent.slice(-FLOW_RECENT_EVENTS), steps, tools: tools.slice(-6) };
}

/** The Markdown a paused session leaves behind for `/pickup`. */
export function flowRenderPause(savedAt, entry) {
  const mark = (status) => (status === 'completed' ? '[x]' : status === 'in_progress' ? '[-]' : '[ ]');
  let md = `# Naron Paused Session Snapshot\n\nSaved at: \`${savedAt}\`\n\n`;
  md += `## ${entry.backend} (\`${entry.id}\`)\n- Workspace: \`${entry.cwd}\`\n- Model: \`${entry.model || ''}\` · Mode: \`${entry.mode || ''}\` · Effort: \`${entry.effort || ''}\`\n`;
  if (entry.steps?.length) {
    md += '\n### Steps\n';
    for (const s of entry.steps) md += `- ${mark(s.status)} ${s.content}\n`;
  }
  if (entry.tools?.length) {
    md += '\n### Recent Tool Calls\n';
    for (const t of entry.tools) md += `- \`${t.title}\` — ${t.status}\n`;
  }
  if (entry.queued?.length) {
    md += '\n### Messages that were still queued\n';
    for (const q of entry.queued) md += `- ${q}\n`;
  }
  if (entry.recent?.length) {
    md += '\n### Recent Conversation Context\n';
    for (const m of entry.recent) md += `**${m.role}:** ${m.text}\n\n`;
  }
  return md;
}

function flowWriteAtomic(file, text) {
  fs.mkdirSync(path.dirname(file), { recursive: true });
  const tmp = `${file}.${process.pid}.tmp`;
  fs.writeFileSync(tmp, text, 'utf8');
  fs.renameSync(tmp, file);
}

/** The settings and the pause checkpoint, in one small file in the bridge's state directory. */
export function flowLoadState(file) {
  try {
    const parsed = JSON.parse(fs.readFileSync(file, 'utf8'));
    return {
      autoresume: parsed?.autoresume === true,
      pause: parsed?.pause && Array.isArray(parsed.pause.sessions) ? parsed.pause : null,
    };
  } catch {
    return { autoresume: false, pause: null };
  }
}

export function flowSaveState(file, state) {
  flowWriteAtomic(file, JSON.stringify({ autoresume: state.autoresume === true, pause: state.pause || null }, null, 2));
}

/**
 * Writes one handoff per paused session (a second pause in the same second never replaces an
 * earlier handoff: the name carries a counter) and returns the checkpoint to keep.
 */
export function flowWritePause(dir, entries, now = new Date()) {
  fs.mkdirSync(dir, { recursive: true });
  const savedAt = now.toISOString().slice(0, 19).replace('T', ' ');
  const prefix = now.toISOString().slice(0, 19).replace(/[-:]/g, '').replace('T', '-');
  const sessions = entries.map((entry, index) => {
    let file;
    for (let n = index; ; n += 1) {
      file = path.join(dir, `${prefix}-${n}-naron-paused.md`);
      try {
        fs.writeFileSync(file, flowRenderPause(savedAt, entry), { encoding: 'utf8', flag: 'wx' });
        break;
      } catch (err) {
        if (err?.code !== 'EEXIST') throw err;
      }
    }
    return { id: entry.id, backend: entry.backend, handoff: file, queued: entry.queued || [], queuedReadOnly: entry.queuedReadOnly || [], readOnly: entry.readOnly === true };
  });
  return { savedAt, sessions };
}

/** What a resumed session is asked, as on Acrux (`/pickup <file> ...`). */
export function flowResumePrompt(handoff) {
  return handoff
    ? `/pickup ${handoff} Resume the paused work, including any interrupted steps, skills, and subagents.`
    : 'Resume the paused work from where we stopped, including any interrupted steps, skills, and subagents.';
}

// --- Turns: what a session remembers (`session.flow`, saved with the session) so that an interruption
// can be told from a normal end, a prompt the agent never got can be resent, and a cut-off turn can
// be continued once. `session.flow = { turn?: {...}, undelivered?: [text] }`.

/** What `/rollover` asks the old session to write first, to one exact file (Acrux `start_rollover_macro`). */
export function flowHandoffPrompt(file) {
  return `/handoff Write the complete handoff to this exact Markdown file: ${file}`;
}

/** What the fresh session of a `/rollover` starts with. */
export function flowPickupPrompt(file) {
  return `/pickup ${file}`;
}

/** What a continued turn is asked (Acrux: "Continue the interrupted work from where you left off."). */
export function flowContinuePrompt() {
  return 'Continue the interrupted work from where you left off.';
}

/**
 * A prompt starts a turn. `auto` marks the continue prompt of an automatic resume (it is not a user
 * message, so it can't be "unseen"); `resumes` counts the automatic resumes in a row;
 * `resend` replaces the unseen messages, which this prompt contains.
 */
export function flowBeginTurn(session, text, { auto = false, resumes = 0, resend = false } = {}) {
  const flow = session.flow && typeof session.flow === 'object' ? session.flow : (session.flow = {});
  flow.turn = { startedAt: Date.now(), seen: false, waiting: false, resumes: auto ? resumes : 0 };
  if (auto) return;
  flow.undelivered = [...(resend ? [] : flow.undelivered || []), String(text)];
}

/** The agent produced something, so it has the prompt. Returns whether anything changed. */
export function flowSeen(session) {
  const flow = session.flow;
  if (!flow?.turn || flow.turn.seen) return false;
  flow.turn.seen = true;
  delete flow.undelivered;
  return true;
}

/** An approval or question is open (or answered) in the running turn. */
export function flowWaiting(session, waiting) {
  const turn = session.flow?.turn;
  if (!turn || turn.waiting === waiting) return false;
  turn.waiting = waiting;
  return true;
}

/** A deliberate bridge restart cuts the running turn off: it is continued whatever Autoresume says. */
export function flowCutOff(session) {
  const turn = session.flow?.turn;
  if (!turn) return false;
  turn.cutOff = true;
  return true;
}

/**
 * The turn ended: 'done', 'cancelled' (Stop) or 'error'. Returns the turn record. Messages the agent
 * never saw stay for `/resend`, unless the user stopped the turn.
 */
export function flowEndTurn(session, outcome) {
  const flow = session.flow;
  if (!flow) return null;
  const turn = flow.turn || null;
  delete flow.turn;
  if (outcome !== 'error' || turn?.seen) delete flow.undelivered;
  if (!flow.undelivered?.length) delete flow.undelivered;
  if (!Object.keys(flow).length) delete session.flow;
  return turn;
}

/** The messages the agent hasn't seen, oldest first. */
export function flowUndelivered(session) {
  return Array.isArray(session.flow?.undelivered) ? session.flow.undelivered.filter((t) => typeof t === 'string' && t.trim()) : [];
}

/** An error that means the agent's process went away, as opposed to one it reported itself. */
export function flowIsProcessExit(message) {
  const text = String(message || '');
  if (/usage limit|rate.?limit|quota|unauthor|not signed in|\/login|invalid api key|credential|authenticat/i.test(text)) return false;
  return /exited|exit code|killed|SIGKILL|SIGTERM|SIGSEGV|SIGABRT|ECONNRESET|EPIPE|not running|stdin|process (ended|closed)|terminated/i.test(text);
}

/**
 * Whether a turn that was cut off is continued. `ctx`: `autoresume` (the setting), `cwdExists`,
 * `limited` (the agent's usage limit is hit), `paused` (a pause checkpoint holds the session).
 * Never: a prompt the agent didn't see (it would be sent twice), an open approval or question, a
 * second resume in a row, a limit, a pause. Acrux has the first three as its "waiting" and
 * "continuing" rules.
 */
export function flowResumeDecision(turn, ctx) {
  const no = (reason) => ({ ok: false, reason });
  if (!turn) return no('no turn');
  if (!turn.seen) return no('the agent never saw the prompt; /resend sends it');
  if (turn.waiting) return no('it was waiting for an answer');
  if ((turn.resumes || 0) >= 1) return no('already resumed once');
  if (ctx.paused) return no('paused');
  if (!ctx.cwdExists) return no('its folder is gone');
  if (ctx.limited) return no('the usage limit is reached');
  if (!(ctx.autoresume || turn.cutOff || ctx.phoneCrash)) return no('autoresume is off');
  if (ctx.phoneCrash && !turn.cutOff) return { ok: true, reason: 'Termux bridge restarted' };
  return { ok: true, reason: turn.cutOff && !ctx.autoresume ? 'cut off by a restart' : 'interrupted' };
}
