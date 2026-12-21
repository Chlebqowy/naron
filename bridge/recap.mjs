// The numbers of the yearly Codex Recap, counted from this machine's Codex sessions the way Codex
// 0.179 counts them (codex-rs/tui/src/recap/{history,tools}.rs, Apache-2.0, Copyright 2025 OpenAI),
// for the app to draw its own film. Only totals leave this file: no prompt, path or ID does, and
// nothing is written. `tools/recap-test.mjs` tests it.
// APK build: server.mjs inlines this file, so keep every top-level name unique (`recap…`).
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import readline from 'node:readline';
import zlib from 'node:zlib';

const RECAP_SOURCES = new Set(['cli', 'vscode', 'atlas', 'chatgpt']);
/** The record's own type and its payload's, from the start of a line: most lines need no parsing. */
const RECAP_KIND = /^\{[^{]*?"type":"(\w+)","payload":\{(?:"type":"(\w+)")?/;
const RECAP_SKIP_OUTER = new Set(['compacted', 'world_state', 'retained_context', 'inter_agent_communication_metadata']);
const RECAP_EVENTS = new Set(['token_count', 'task_started', 'turn_started', 'user_message', 'item_completed', 'thread_goal_updated',
  'sub_agent_activity', 'image_generation_end', 'mcp_tool_call_end', 'patch_apply_end', 'web_search_end']);
const RECAP_CALLS = new Set(['function_call', 'custom_tool_call', 'web_search_call', 'tool_search_call', 'local_shell_call', 'image_generation_call']);

function recapFiles(codexHome) {
  const files = new Map();
  const pending = [path.join(codexHome, 'archived_sessions'), path.join(codexHome, 'sessions')];
  while (pending.length) {
    const dir = pending.pop();
    let entries = [];
    try { entries = fs.readdirSync(dir, { withFileTypes: true }); } catch {}
    for (const entry of entries) {
      const file = path.join(dir, entry.name);
      if (entry.isDirectory()) pending.push(file);
      // One file per rollout: active before archived, plain before compressed.
      else if (entry.isFile() && /^rollout-.*\.jsonl(\.zst)?$/.test(entry.name)) {
        const name = entry.name.replace(/\.zst$/, '');
        const known = files.get(name);
        if (!known || (known.endsWith('.zst') && !file.endsWith('.zst'))) files.set(name, file);
      }
    }
  }
  return [...files.values()].sort().reverse();
}

/** The signed-in ChatGPT account; sessions of another one don't count. */
function recapAccount(codexHome) {
  try {
    const { tokens } = JSON.parse(fs.readFileSync(path.join(codexHome, 'auth.json'), 'utf8'));
    const claims = JSON.parse(Buffer.from(tokens.id_token.split('.')[1], 'base64url').toString('utf8'));
    return { user: claims['https://api.openai.com/auth']?.chatgpt_user_id, account: tokens.account_id };
  } catch { return {}; }
}

function recapInteractive(meta) {
  const source = typeof meta.source === 'string' ? meta.source : meta.source?.custom;
  return RECAP_SOURCES.has(source) && !meta.parent_thread_id && !meta.agent_nickname && !meta.attached_thread
    && (!meta.thread_source || meta.thread_source === 'user');
}

function recapMine(meta, { user, account }) {
  return !meta.account_scoped
    || ((!meta.creator_user_id || !user || meta.creator_user_id === user)
      && (!meta.creator_account_id || !account || meta.creator_account_id === account));
}

const recapImageMade = (img) => !img.failure && (img.status === 'completed'
  || (img.status === 'generating' && Boolean(img.savedPath || img.saved_path) && Boolean(img.result)));

function recapResponse(thread, p) {
  const id = p.call_id || p.id;
  if (p.type === 'image_generation_call') {
    if (p.id) (p.status === 'completed' ? thread.images : thread.calls).add(p.id);
  } else if (id) thread.calls.add(id);
  else if (p.type === 'tool_search_call' && p.execution === 'server') thread.unkeyed += 1;
}

function recapItem(thread, p, time) {
  const item = p.item || {};
  switch (item.type) {
    case 'UserMessage':
      if ((item.content || []).some((part) => part.type !== 'text' || String(part.text || '').trim())) {
        const key = `item:${item.id}`;
        if (!thread.prompts.has(key)) thread.prompts.set(key, { time, turn: p.turn_id });
      }
      break;
    case 'SubAgentActivity':
      if (item.kind === 'started') thread.agents.add(item.agent_thread_id);
      break;
    case 'CollabAgentToolCall':
      if (/^spawn_?agent$/i.test(item.tool || '')) for (const id of item.receiver_thread_ids || []) thread.agents.add(id);
      thread.calls.add(item.id);
      break;
    case 'ImageGeneration':
      (item.status === 'completed' ? thread.images : thread.calls).add(item.id);
      break;
    case 'Extension':
      if (item.kind === 'image_gen.generation') (recapImageMade(item) ? thread.images : thread.calls).add(item.id);
      else if (item.kind === 'web.search') thread.calls.add(item.id);
      break;
    case 'CommandExecution':
      if (!/^user_?shell$/i.test(item.source || '')) thread.calls.add(item.id);
      break;
    case 'McpToolCall': case 'FileChange': case 'WebSearch': case 'DynamicToolCall': case 'ImageView':
      thread.calls.add(item.id);
      break;
    default:
  }
}

function recapEvent(thread, p, time) {
  switch (p.type) {
    case 'thread_goal_updated':
      if (p.goal?.status === 'complete') {
        thread.goals.add(p.goal.created_at ?? p.goal.createdAt);
        thread.longestGoal = Math.max(thread.longestGoal, Number(p.goal.time_used_seconds ?? p.goal.timeUsedSeconds) || 0);
      }
      break;
    case 'sub_agent_activity':
      if (p.kind === 'started') thread.agents.add(p.agent_thread_id);
      break;
    case 'image_generation_end':
      (recapImageMade(p) ? thread.images : thread.calls).add(p.call_id);
      break;
    case 'mcp_tool_call_end': case 'patch_apply_end': case 'web_search_end':
      thread.calls.add(p.call_id);
      break;
    case 'user_message':
      if (String(p.message || '').trim() || [p.images, p.file_ids, p.local_images, p.audio, p.audio_references, p.local_audio].some((list) => list?.length)) {
        thread.prompts.set(`legacy:${thread.prompts.size}`, { time, turn: thread.turn });
      }
      break;
    case 'item_completed':
      recapItem(thread, p, time);
      break;
    default:
  }
}

async function recapThread(file, year, now, who) {
  const raw = fs.createReadStream(file, { highWaterMark: 1 << 20 });
  let input = raw;
  if (file.endsWith('.zst')) {
    // Node 22.15 and newer.
    if (!zlib.createZstdDecompress) { raw.destroy(); return null; }
    input = raw.pipe(zlib.createZstdDecompress());
    raw.on('error', (err) => input.destroy(err));
  }
  const lines = readline.createInterface({ input, crlfDelay: Infinity });
  const thread = { id: '', prompts: new Map(), models: new Map(), turn: '', goals: new Set(), longestGoal: 0, agents: new Set(),
    calls: new Set(), images: new Set(), unkeyed: 0, seenTokens: 0, tokens: 0 };
  let meta = null;
  let ownTokens = 0;
  try {
    for await (const line of lines) {
      const kind = RECAP_KIND.exec(line.slice(0, 400));
      if (kind && meta) {
        const [, outer, inner] = kind;
        if (RECAP_SKIP_OUTER.has(outer) || (outer === 'event_msg' && !RECAP_EVENTS.has(inner)) || (outer === 'response_item' && !RECAP_CALLS.has(inner))) continue;
      }
      let record;
      try { record = JSON.parse(line); } catch { continue; }
      const p = record?.payload;
      if (!p || typeof p !== 'object') continue;
      if (record.type === 'session_meta') {
        // Forks can carry their parent's header after their own.
        if (meta) continue;
        if (!recapInteractive(p) || !recapMine(p, who)) return null;
        meta = p;
        thread.id = p.id;
        continue;
      }
      const time = Date.parse(record.timestamp);
      if (!meta || !(time <= now)) continue;
      const recorded = new Date(time).getFullYear();
      if (recorded > year) continue;
      const inYear = recorded === year;
      if (record.type === 'turn_context') {
        if (p.turn_id) thread.turn = p.turn_id;
        if (!thread.models.has(thread.turn)) thread.models.set(thread.turn, String(p.model || ''));
      } else if (record.type === 'token_usage_record') {
        if (inYear) ownTokens += Math.max(0, Number(p.usage?.total_tokens) || 0);
      } else if (record.type === 'response_item') {
        if (inYear) recapResponse(thread, p);
      } else if (p.type === 'task_started' || p.type === 'turn_started') {
        thread.turn = p.turn_id;
      } else if (p.type === 'token_count') {
        const usage = p.info?.total_token_usage;
        if (!usage) continue;
        const total = Math.max(0, Number(usage.total_tokens) || 0);
        // Codex fills the counter when the context window overflows; nothing was used.
        const filled = p.info.model_context_window === total && !usage.input_tokens && !usage.output_tokens;
        if (inYear && !filled && total > thread.seenTokens) thread.tokens += total - thread.seenTokens;
        thread.seenTokens = total;
      } else if (inYear && record.type === 'event_msg') recapEvent(thread, p, time);
    }
  } catch { return null; } finally { lines.close(); raw.destroy(); }
  if (!meta) return null;
  // A reverted session repeats its start; count only what this file added.
  if (meta.history_base) thread.tokens = ownTokens;
  return thread;
}

/** The totals of `year`, or null below Codex's own minimum for a recap. */
export async function recapStats(year, { env = process.env, home = os.homedir(), now = Date.now() } = {}) {
  const codexHome = env.CODEX_HOME || path.join(home, '.codex');
  const who = recapAccount(codexHome);
  const days = new Set();
  const weekdays = [0, 0, 0, 0, 0, 0, 0];
  const models = new Map();
  const activity = new Map();
  const sum = { goals: 0, longestGoal: 0, images: 0, agents: 0, tools: 0, tokens: 0, prompts: 0 };
  for (const file of recapFiles(codexHome)) {
    const thread = await recapThread(file, year, now, who);
    if (!thread) continue;
    const mine = activity.get(thread.id) || { days: new Set(), prompts: 0 };
    activity.set(thread.id, mine);
    for (const { time, turn } of thread.prompts.values()) {
      const at = new Date(time);
      const day = Math.round(Date.UTC(at.getFullYear(), at.getMonth(), at.getDate()) / 86_400_000);
      days.add(day);
      mine.days.add(day);
      weekdays[(at.getDay() + 6) % 7] += 1;
      const model = thread.models.get(turn)?.replace(/[^\x21-\x7e]/g, '').slice(0, 60);
      if (model) {
        const known = models.get(model) || { name: model, prompts: 0, first: time };
        known.prompts += 1;
        known.first = Math.min(known.first, time);
        models.set(model, known);
      }
    }
    mine.prompts += thread.prompts.size;
    sum.prompts += thread.prompts.size;
    sum.goals += thread.goals.size;
    sum.longestGoal = Math.max(sum.longestGoal, thread.longestGoal);
    sum.images += thread.images.size;
    sum.agents += thread.agents.size;
    sum.tools += new Set([...thread.calls, ...thread.images]).size + thread.unkeyed;
    sum.tokens += thread.tokens;
  }
  const threads = [...activity.values()].filter((t) => t.prompts > 0);
  if (sum.prompts < 5 || threads.length < 3 || days.size < 2) return null;
  let streak = 0;
  let run = 0;
  for (const day of [...days].sort((a, b) => a - b)) {
    run = days.has(day - 1) ? run + 1 : 1;
    streak = Math.max(streak, run);
  }
  const longest = threads.map((t) => [t.days.size, t.prompts]).sort((a, b) => b[0] - a[0] || b[1] - a[1])[0];
  return {
    year,
    ...sum,
    conversations: threads.length,
    days: days.size,
    streak,
    weekdays,
    longestDays: longest[0],
    longestPrompts: longest[1],
    models: [...models.values()].sort((a, b) => b.prompts - a.prompts || a.first - b.first || (a.name < b.name ? -1 : 1))
      .slice(0, 2).map(({ name, prompts }) => ({ name, prompts })),
  };
}
