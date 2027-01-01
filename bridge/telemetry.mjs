import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';

// Keep only one JSONL record in memory. Tool output and embedded images can be
// enormous. Skip oversized records up to the next delimiter, even in reverse.
// Split bytes before decoding so a UTF-8 character may straddle blocks.
export function* usageLines(file, reverse = false) {
  const block = Buffer.allocUnsafe(64 * 1024);
  const maxLine = 4 * 1024 * 1024;
  let fd;
  try {
    fd = fs.openSync(file, 'r');
    const size = fs.fstatSync(fd).size;
    let pos = reverse ? size : 0;
    let fragments = [];
    let length = 0;
    while (reverse ? pos > 0 : pos < size) {
      const count = Math.min(block.length, reverse ? pos : size - pos);
      if (reverse) pos -= count;
      if (fs.readSync(fd, block, 0, count, pos) !== count) return; // truncated
      if (!reverse) pos += count;
      let edge = reverse ? count : 0;
      while (reverse ? edge > 0 : edge < count) {
        const nl = reverse ? block.lastIndexOf(10, edge - 1) : block.subarray(0, count).indexOf(10, edge);
        const part = reverse ? block.subarray(nl + 1, edge) : block.subarray(edge, nl < 0 ? count : nl);
        length += part.length;
        if (nl < 0) {
          if (length <= maxLine) fragments.push(Buffer.from(part));
          break;
        }
        if (length && length <= maxLine) {
          if (!fragments.length) yield part.toString();
          else {
            fragments.push(part);
            yield Buffer.concat(reverse ? fragments.reverse() : fragments).toString();
          }
        }
        fragments = [];
        length = 0;
        edge = reverse ? nl : nl + 1;
      }
    }
    if (length && length <= maxLine) yield Buffer.concat(reverse ? fragments.reverse() : fragments).toString();
  } finally {
    if (fd !== undefined) fs.closeSync(fd);
  }
}

function telemetryParseTs(raw) {
  if (typeof raw === 'number' && Number.isFinite(raw)) {
    return raw > 1e12 ? Math.floor(raw / 1000) : Math.floor(raw);
  }
  if (typeof raw !== 'string' || !raw.trim()) return null;
  const ms = Date.parse(raw);
  return Number.isFinite(ms) ? Math.floor(ms / 1000) : null;
}

function telemetryNonNeg(v) {
  const n = Number(v);
  return Number.isFinite(n) && n > 0 ? Math.floor(n) : 0;
}

function telemetryCleanTitle(raw) {
  let s = String(raw || '');
  const tagStart = s.indexOf('<USER_REQUEST>');
  if (tagStart !== -1) s = s.slice(tagStart + '<USER_REQUEST>'.length);
  const tagEnd = s.indexOf('</USER_REQUEST>');
  if (tagEnd !== -1) s = s.slice(0, tagEnd);
  for (const line of s.split(/\r?\n/)) {
    const trimmed = line.trim();
    if (!trimmed) continue;
    if (trimmed.startsWith('[Acrux runtime]') || trimmed.startsWith('[Naron runtime]')) continue;
    return trimmed.slice(0, 120);
  }
  return '';
}


// ---- Agents and categories (ported from Acrux `src/telemetry/data.rs`) --------------------------
// Every call belongs to an agent: a main thread or a subagent. `scanUsageAnalytics` returns the
// agents once in `agents` and each call points at its agent with `agent` (an index).

const CATEGORY_KEYWORDS = {
  review: ['review', 'reviews', 'audit', 'critique', 'assess', 'evaluate', 'grade'],
  research: ['research', 'investigate', 'explore', 'find', 'search', 'locate', 'survey', 'look', 'analyze', 'analyse', 'study', 'compare', 'map', 'scan'],
  build: ['implement', 'build', 'write', 'create', 'add', 'make', 'port', 'generate', 'refactor', 'update', 'convert', 'migrate', 'draft', 'compose'],
  test: ['test', 'tests', 'verify', 'validate', 'check', 'run', 'benchmark', 'qa'],
  fix: ['fix', 'debug', 'diagnose', 'repair', 'patch'],
  read: ['fetch', 'read', 'summarize', 'summarise', 'download'],
  plan: ['design', 'plan', 'architect', 'outline'],
  security: ['exploit', 'attack', 'pentest', 'security', 'threat'],
};
const GENERIC_AGENT_TYPES = new Set(['', 'general-purpose', 'fork', 'claude', 'self']);

/** Category of a subagent: an explicit "tag: ..." / "[tag] ..." prefix on its description, else a
 * keyword from the description's first word, else its agent type. Returns [category, source]. */
export function telemetryCategorize(description, agentType) {
  const d = String(description || '').trim();
  const valid = (raw) => {
    const c = raw.trim();
    return c.length > 0 && c.length <= 24 && c.split(/\s+/).length <= 2 && /^[\p{L}\p{N} _\-/]+$/u.test(c);
  };
  if (d.startsWith('[')) {
    const end = d.indexOf(']');
    if (end > 0 && valid(d.slice(1, end))) return [d.slice(1, end).trim().toLowerCase(), 'tag'];
  }
  const colon = d.indexOf(':');
  if (colon >= 0 && valid(d.slice(0, colon)) && d.slice(colon + 1).trim()) {
    return [d.slice(0, colon).trim().toLowerCase(), 'tag'];
  }
  const first = (d.split(/\s+/)[0] || '').replace(/^[^\p{L}\p{N}]+|[^\p{L}\p{N}]+$/gu, '').toLowerCase();
  for (const [category, words] of Object.entries(CATEGORY_KEYWORDS)) {
    if (words.includes(first)) return [category, 'keyword'];
  }
  if (GENERIC_AGENT_TYPES.has(agentType || '')) return ['untagged', 'agent type'];
  return [String(agentType), 'agent type'];
}

function telemetryMainAgent(id, category = 'main thread', description = '') {
  return { id, sub: false, type: 'main', description, category, categorySource: category, depth: 0 };
}

function telemetrySubAgent(id, type, description, depth) {
  const [category, categorySource] = telemetryCategorize(description, type);
  return { id, sub: true, type, description, category, categorySource, depth };
}

/** Gemini CLI and Codex recordings: one agent per recording, merged into the parent's session. */
function telemetryInsertRecording(reg, provider, rec) {
  if (!rec.calls.length || reg.seen.has(`${provider}\0${rec.id}`)) return;
  reg.seen.add(`${provider}\0${rec.id}`);
  const sid = rec.parent || rec.id;
  const key = `${provider}\0${sid}`;
  let session = reg.sessions.get(key);
  if (!session) {
    session = { id: sid, project: rec.project, title: '' };
    reg.sessions.set(key, session);
  }
  if (sid === rec.id) {
    session.title = rec.title;
    session.project = rec.project;
  }
  const agent = rec.subagent
    ? telemetrySubAgent(rec.id, 'subagent', rec.title, 1)
    : telemetryMainAgent(rec.id, 'main', rec.title);
  for (const call of rec.calls) {
    call.provider = provider;
    call._agent = agent;
    call._session = session;
    reg.calls.push(call);
  }
}

/** Copies session fields onto calls and replaces agent references by indexes into `agents`. */
function telemetryFinish(reg) {
  const agents = [];
  const index = new Map();
  for (const call of reg.calls) {
    if (call._session) {
      call.sessionId = call._session.id;
      call.project = call._session.project;
      call.title = call._session.title;
      delete call._session;
    }
    const agent = call._agent;
    delete call._agent;
    if (!agent) continue;
    if (!index.has(agent)) {
      index.set(agent, agents.length);
      agents.push(agent);
    }
    call.agent = index.get(agent);
  }
  return agents;
}

function telemetryCollectFiles(root, predicate, counters, skipDirs = new Set()) {
  const out = [];
  if (!root || !fs.existsSync(root)) return out;
  const walk = (dir) => {
    let entries;
    try {
      entries = fs.readdirSync(dir, { withFileTypes: true });
    } catch {
      counters.badFiles += 1;
      return;
    }
    for (const entry of entries) {
      const full = path.join(dir, entry.name);
      if (entry.isDirectory()) {
        if (skipDirs.has(entry.name)) continue;
        walk(full);
      } else if (entry.isFile() && predicate(full, entry.name)) {
        out.push(full);
      }
    }
  };
  walk(root);
  out.sort();
  return out;
}

function telemetryScanClaude(root, reg, counters) {
  const calls = reg.calls;
  if (!root || !fs.existsSync(root)) return;
  const skip = new Set(['tool-results', 'memory', '.system_generated']);
  const files = telemetryCollectFiles(root, (_full, name) => name.endsWith('.jsonl'), counters, skip);
  counters.files += files.length;

  const dirProject = new Map();
  const sessionTitle = new Map();
  const byMsg = new Map();
  const claudeCalls = [];
  const mainAgents = new Map();

  for (const file of files) {
    const rel = path.relative(root, file);
    const projectDir = rel.split(path.sep)[0] || '';
    const isSub = path.basename(path.dirname(file)) === 'subagents';
    const stem = path.basename(file, '.jsonl');
    const parentSid = isSub ? path.basename(path.dirname(path.dirname(file))) : stem;

    let subAgent = null;
    if (isSub) {
      let meta = {};
      try {
        meta = JSON.parse(fs.readFileSync(file.replace(/\.jsonl$/, '.meta.json'), 'utf8')) || {};
      } catch {
        // A subagent without a .meta.json is still a subagent, just untyped.
      }
      const depth = Number(meta.spawnDepth);
      subAgent = telemetrySubAgent(
        stem.replace(/^agent-/, ''),
        typeof meta.agentType === 'string' ? meta.agentType : '',
        typeof meta.description === 'string' ? meta.description : '',
        Number.isFinite(depth) && depth >= 0 ? depth : 1,
      );
    }

    let raw;
    try {
      raw = fs.readFileSync(file, 'utf8');
    } catch {
      counters.badFiles += 1;
      continue;
    }
    for (const line of raw.split('\n')) {
      const trimmed = line.trim();
      if (!trimmed) continue;
      if (!trimmed.includes('"usage"') && !trimmed.includes('"ai-title"') && !trimmed.includes('"agent-name"')) {
        continue;
      }
      let obj;
      try {
        obj = JSON.parse(trimmed);
      } catch {
        counters.badLines += 1;
        continue;
      }
      const sid = typeof obj.sessionId === 'string' && obj.sessionId ? obj.sessionId : parentSid;
      if (typeof obj.cwd === 'string' && obj.cwd && projectDir && !dirProject.has(projectDir)) {
        dirProject.set(projectDir, obj.cwd);
      }
      if (!isSub && (obj.type === 'ai-title' || obj.type === 'agent-name')) {
        const title = String(obj.aiTitle || obj.agentName || '').trim();
        if (title) sessionTitle.set(sid, title.slice(0, 120));
        continue;
      }
      if (obj.type !== 'assistant') continue;
      const msg = obj.message;
      const u = msg && msg.usage;
      if (!msg || !u || typeof u !== 'object') continue;
      const model = typeof msg.model === 'string' ? msg.model : '';
      if (!model || model.startsWith('<')) continue;
      const ts = telemetryParseTs(obj.timestamp);
      if (ts === null) continue;

      const totalWrite = telemetryNonNeg(u.cache_creation_input_tokens);
      const cc = u.cache_creation && typeof u.cache_creation === 'object' ? u.cache_creation : null;
      const hasSplit = cc && (cc.ephemeral_5m_input_tokens !== undefined || cc.ephemeral_1h_input_tokens !== undefined);
      const write5m = hasSplit ? telemetryNonNeg(cc.ephemeral_5m_input_tokens) : totalWrite;
      const write1h = hasSplit ? telemetryNonNeg(cc.ephemeral_1h_input_tokens) : 0;
      const inputTokens = telemetryNonNeg(u.input_tokens);
      const cacheReadTokens = telemetryNonNeg(u.cache_read_input_tokens);
      const outputTokens = telemetryNonNeg(u.output_tokens);
      const thinkingTokens = telemetryNonNeg(u.output_tokens_details?.thinking_tokens);
      const webSearches = telemetryNonNeg(u.server_tool_use?.web_search_requests);
      const fast = u.speed === 'fast';

      const rec = {
        timestamp: ts,
        provider: 'claude',
        project: (typeof obj.cwd === 'string' && obj.cwd) || dirProject.get(projectDir) || projectDir,
        sessionId: sid,
        title: sessionTitle.get(sid) || '',
        model,
        inputTokens,
        cacheWrite5mTokens: write5m,
        cacheWrite1hTokens: write1h,
        cacheReadTokens,
        outputTokens,
        thinkingTokens,
        webSearches,
        fast,
        _projectDir: projectDir,
        _agent: subAgent || mainAgents.get(sid) || mainAgents.set(sid, telemetryMainAgent(sid)).get(sid),
      };
      const mid = typeof msg.id === 'string' ? msg.id : '';
      if (mid && byMsg.has(mid)) {
        const prev = claudeCalls[byMsg.get(mid)];
        prev.inputTokens = Math.max(prev.inputTokens, rec.inputTokens);
        prev.cacheWrite5mTokens = Math.max(prev.cacheWrite5mTokens, rec.cacheWrite5mTokens);
        prev.cacheWrite1hTokens = Math.max(prev.cacheWrite1hTokens, rec.cacheWrite1hTokens);
        prev.cacheReadTokens = Math.max(prev.cacheReadTokens, rec.cacheReadTokens);
        prev.outputTokens = Math.max(prev.outputTokens, rec.outputTokens);
        prev.thinkingTokens = Math.max(prev.thinkingTokens, rec.thinkingTokens);
        prev.webSearches = Math.max(prev.webSearches, rec.webSearches);
      } else {
        if (mid) byMsg.set(mid, claudeCalls.length);
        claudeCalls.push(rec);
      }
    }
  }

  for (const rec of claudeCalls) {
    if (rec._projectDir && dirProject.has(rec._projectDir) && rec.project === rec._projectDir) {
      rec.project = dirProject.get(rec._projectDir);
    }
    if (!rec.title && sessionTitle.has(rec.sessionId)) {
      rec.title = sessionTitle.get(rec.sessionId);
    }
    delete rec._projectDir;
    calls.push(rec);
  }
}

function telemetryUnquote(value) {
  if (typeof value === 'string') {
    try {
      const parsed = JSON.parse(value);
      return typeof parsed === 'string' ? parsed : value;
    } catch {
      return value;
    }
  }
  return value === undefined || value === null ? '' : JSON.stringify(value);
}

/** First 80 characters of a request with whitespace collapsed (a subagent's description). */
function telemetryAgyDescription(content) {
  let body = String(content || '');
  const start = body.indexOf('<USER_REQUEST>');
  if (start !== -1) body = body.slice(start + '<USER_REQUEST>'.length);
  const end = body.indexOf('</USER_REQUEST>');
  if (end !== -1) body = body.slice(0, end);
  const collapsed = body.split(/\s+/).filter(Boolean).join(' ');
  const chars = [...collapsed];
  return chars.length > 80 ? `${chars.slice(0, 79).join('')}…` : collapsed;
}

/** Known conversation ids mentioned in `text` (36 characters with dashes at 8, 13, 18, 23). */
function telemetryKnownIds(text, known, exclude) {
  const out = [];
  for (let i = 0; i + 36 <= text.length; i += 1) {
    if (text[i + 8] !== '-' || text[i + 13] !== '-' || text[i + 18] !== '-' || text[i + 23] !== '-') continue;
    const candidate = text.slice(i, i + 36);
    if (candidate !== exclude && known.has(candidate)) {
      if (!out.includes(candidate)) out.push(candidate);
      i += 35;
    }
  }
  return out;
}

function telemetryScanAgy(roots, reg, counters) {
  const transcripts = [];
  const seenConvs = new Set();
  for (const root of roots) {
    if (!root || !fs.existsSync(root)) continue;
    let entries;
    try {
      entries = fs.readdirSync(root, { withFileTypes: true });
    } catch {
      counters.badFiles += 1;
      continue;
    }
    for (const entry of entries) {
      if (!entry.isDirectory() || seenConvs.has(entry.name)) continue;
      const transcript = path.join(root, entry.name, '.system_generated', 'logs', 'transcript.jsonl');
      if (!fs.existsSync(transcript)) continue;
      seenConvs.add(entry.name);
      transcripts.push([entry.name, transcript]);
    }
  }

  const convs = [];
  const childMeta = new Map(); // child conversation id -> { parent, type, description }
  for (const [convId, transcript] of transcripts) {
    counters.files += 1;
    let raw;
    try {
      raw = fs.readFileSync(transcript, 'utf8');
    } catch {
      counters.badFiles += 1;
      continue;
    }
    let title = '';
    let project = '';
    const calls = [];
    const seenSteps = new Set();
    const pendingSpawns = [];
    for (const line of raw.split('\n')) {
      const trimmed = line.trim();
      if (!trimmed) continue;
      const wantTitle = !title && trimmed.includes('"USER_INPUT"');
      const isPlanner = trimmed.includes('"PLANNER_RESPONSE"');
      const maybeSpawnResult = pendingSpawns.length > 0 && trimmed.includes('"GENERIC"');
      if (!wantTitle && !isPlanner && !maybeSpawnResult) continue;
      let obj;
      try {
        obj = JSON.parse(trimmed);
      } catch {
        counters.badLines += 1;
        continue;
      }
      if (obj.type === 'USER_INPUT' && !title && typeof obj.content === 'string') {
        title = telemetryCleanTitle(obj.content);
        continue;
      }
      if (obj.type === 'GENERIC' && pendingSpawns.length > 0 && typeof obj.content === 'string') {
        for (const childId of telemetryKnownIds(obj.content, seenConvs, convId)) {
          if (childMeta.has(childId)) continue;
          const [type, description] = pendingSpawns.shift() || ['subagent', ''];
          childMeta.set(childId, { parent: convId, type, description });
        }
        continue;
      }
      if (obj.type !== 'PLANNER_RESPONSE') continue;
      let webSearches = 0;
      if (Array.isArray(obj.tool_calls)) {
        for (const tc of obj.tool_calls) {
          if (tc?.name === 'search_web') webSearches += 1;
          const args = tc?.args && typeof tc.args === 'object' ? tc.args : null;
          if (!args) continue;
          if (!project) {
            for (const k of ['Path', 'Cwd', 'TargetFile', 'AbsolutePath', 'SearchPath', 'DirectoryPath']) {
              const v = args[k];
              if (typeof v === 'string' && v.trim()) {
                const clean = v.replace(/^"|"$/g, '');
                const dir = path.extname(clean) ? path.dirname(clean) : clean;
                if (dir && dir !== '.') {
                  project = dir;
                  break;
                }
              }
            }
          }
          if (tc.name === 'invoke_subagent') {
            const role = telemetryUnquote(args.Role);
            pendingSpawns.push([
              telemetryUnquote(args.TypeName),
              role || (args.Prompt === undefined ? '' : telemetryAgyDescription(telemetryUnquote(args.Prompt))),
            ]);
          } else if (tc.name === 'swarm' && telemetryUnquote(args.action) === 'add') {
            pendingSpawns.push(['swarm', telemetryUnquote(args.name)]);
          }
        }
      }
      const model = typeof obj.model === 'string' ? obj.model : '';
      if (!model || model.startsWith('<')) continue;
      if (obj.input_tokens === undefined && obj.output_tokens === undefined && obj.cache_read_tokens === undefined) {
        continue;
      }
      const ts = telemetryParseTs(obj.created_at);
      if (ts === null) continue;
      if (typeof obj.step_index === 'number') {
        if (seenSteps.has(obj.step_index)) continue;
        seenSteps.add(obj.step_index);
      }
      const inputTokens = telemetryNonNeg(obj.input_tokens);
      const cacheReadTokens = telemetryNonNeg(obj.cache_read_tokens);
      const outputTokens = telemetryNonNeg(obj.output_tokens);
      const thinkingTokens = telemetryNonNeg(obj.thinking_tokens);
      if (inputTokens === 0 && cacheReadTokens === 0 && outputTokens === 0) continue;
      calls.push({
        timestamp: ts,
        provider: 'agy',
        project: '',
        sessionId: '',
        title: '',
        model,
        inputTokens,
        cacheWrite5mTokens: 0,
        cacheWrite1hTokens: 0,
        cacheReadTokens,
        outputTokens,
        thinkingTokens,
        webSearches,
        fast: false,
      });
    }
    convs.push({ id: convId, title, project, calls });
  }

  // A subagent's conversation belongs to the session of the conversation that started it.
  const byId = new Map(convs.map((conv) => [conv.id, conv]));
  const resolveRoot = (id) => {
    let cur = id;
    let depth = 0;
    const seen = new Set();
    while (childMeta.has(cur) && !seen.has(cur)) {
      seen.add(cur);
      cur = childMeta.get(cur).parent;
      depth += 1;
    }
    return [cur, depth];
  };
  const mainAgents = new Map();
  for (const conv of convs) {
    if (!conv.calls.length) continue;
    const [rootId, depth] = resolveRoot(conv.id);
    const root = byId.get(rootId) || conv;
    const session = { id: rootId, project: root.project || conv.project, title: root.title };
    let agent;
    if (depth === 0) {
      agent = mainAgents.get(rootId) || telemetryMainAgent(conv.id);
      mainAgents.set(rootId, agent);
    } else {
      const meta = childMeta.get(conv.id);
      agent = telemetrySubAgent(conv.id, meta?.type || '', meta?.description || conv.title, depth);
    }
    for (const call of conv.calls) {
      call._agent = agent;
      call._session = session;
      reg.calls.push(call);
    }
  }
}

function telemetryScanGemini(root, reg, counters) {
  if (!root || !fs.existsSync(root)) return;
  const files = telemetryCollectFiles(
    root,
    (full, name) => {
      if (!name.startsWith('session-') || (!name.endsWith('.json') && !name.endsWith('.jsonl'))) return false;
      const rel = path.relative(root, path.dirname(full));
      return rel.split(path.sep).includes('chats');
    },
    counters,
  );
  for (const file of files.reverse()) {
    counters.files += 1;
    let raw;
    try {
      raw = fs.readFileSync(file, 'utf8');
    } catch {
      counters.badFiles += 1;
      continue;
    }
    const parts = path.relative(root, file).split(path.sep);
    const chatsIdx = parts.indexOf('chats');
    const project = chatsIdx > 0 ? parts[chatsIdx - 1] : '';
    let sessionId = '';
    let title = '';
    let subagent = false;
    const byMsg = new Map();

    const applyMessage = (row) => {
      if (!row || typeof row !== 'object') return;
      if (row.type === 'user' && !title) {
        const c = row.content;
        const text = typeof c === 'string'
          ? c
          : Array.isArray(c) ? c.find((p) => typeof p?.text === 'string')?.text : '';
        if (text) title = telemetryCleanTitle(text);
      }
      if (row.type !== 'gemini' || !row.tokens || typeof row.tokens !== 'object') return;
      const id = typeof row.id === 'string' ? row.id : '';
      const ts = telemetryParseTs(row.timestamp);
      if (!id || ts === null) return;
      const tok = row.tokens;
      const rawIn = telemetryNonNeg(tok.input);
      const cached = Math.min(telemetryNonNeg(tok.cached), rawIn);
      const tool = telemetryNonNeg(tok.tool);
      const thinking = telemetryNonNeg(tok.thoughts);
      const output = telemetryNonNeg(tok.output) + thinking;
      const input = (rawIn - cached) + tool;
      if (input === 0 && cached === 0 && output === 0) return;
      byMsg.set(id, {
        timestamp: ts,
        provider: 'gemini',
        project,
        sessionId: '',
        title: '',
        model: typeof row.model === 'string' && row.model ? row.model : 'Unknown Gemini model',
        inputTokens: input,
        cacheWrite5mTokens: 0,
        cacheWrite1hTokens: 0,
        cacheReadTokens: cached,
        outputTokens: output,
        thinkingTokens: thinking,
        webSearches: 0,
        fast: false,
      });
    };

    const applyValue = (val) => {
      if (!val || typeof val !== 'object') return;
      const meta = val.$set && typeof val.$set === 'object' ? val.$set : val;
      if (typeof meta.sessionId === 'string' && meta.sessionId) sessionId = meta.sessionId;
      if (typeof meta.summary === 'string' && meta.summary.trim()) title = meta.summary.trim().slice(0, 120);
      if (typeof meta.kind === 'string') subagent = meta.kind === 'subagent';
      if (Array.isArray(meta.messages)) {
        for (const row of meta.messages) applyMessage(row);
      } else {
        applyMessage(val);
      }
    };

    if (file.endsWith('.json')) {
      try {
        applyValue(JSON.parse(raw));
      } catch {
        counters.badLines += 1;
        continue;
      }
    } else {
      for (const line of raw.split('\n')) {
        const trimmed = line.trim();
        if (!trimmed) continue;
        try {
          applyValue(JSON.parse(trimmed));
        } catch {
          counters.badLines += 1;
        }
      }
    }
    if (!sessionId) continue;
    const recCalls = [...byMsg.values()].sort((a, b) => a.timestamp - b.timestamp);
    telemetryInsertRecording(reg, 'gemini', { id: sessionId, parent: null, project, title, subagent, calls: recCalls });
  }
}

function telemetryScanCodex(roots, reg, counters) {
  for (const root of roots) {
    if (!root || !fs.existsSync(root)) continue;
    const files = telemetryCollectFiles(
      root,
      (_full, name) => name.startsWith('rollout-') && name.endsWith('.jsonl'),
      counters,
    );
    for (const file of files) {
      counters.files += 1;
      let raw;
      try {
        raw = fs.readFileSync(file, 'utf8');
      } catch {
        counters.badFiles += 1;
        continue;
      }
      let sessionId = '';
      let parent = null;
      let subagent = false;
      let project = '';
      let title = '';
      let model = '';
      let prev = { input: 0, cached: 0, output: 0, reasoning: 0 };
      const fileCalls = [];

      for (const line of raw.split('\n')) {
        const trimmed = line.trim();
        if (!trimmed) continue;
        let ev;
        try {
          ev = JSON.parse(trimmed);
        } catch {
          counters.badLines += 1;
          continue;
        }
        const p = ev.payload || {};
        if (ev.type === 'session_meta') {
          if (typeof p.id === 'string' && p.id) sessionId = p.id;
          if (typeof p.cwd === 'string') project = p.cwd;
          subagent = Boolean(p.source && typeof p.source === 'object' && 'subagent' in p.source);
          const spawn = p.source?.subagent?.thread_spawn?.parent_thread_id;
          parent = typeof spawn === 'string' && spawn ? spawn : null;
          if (typeof p.agent_nickname === 'string' && p.agent_nickname) title = p.agent_nickname;
        } else if (ev.type === 'turn_context') {
          if (typeof p.model === 'string' && p.model) model = p.model;
        } else if (ev.type === 'event_msg') {
          if (p.type === 'user_message' && !title && typeof p.message === 'string') {
            title = telemetryCleanTitle(p.message);
          } else if (p.type === 'token_count' && p.info && typeof p.info === 'object') {
            const tu = p.info.total_token_usage;
            if (!tu || typeof tu !== 'object') continue;
            const total = {
              input: telemetryNonNeg(tu.input_tokens),
              cached: telemetryNonNeg(tu.cached_input_tokens),
              output: telemetryNonNeg(tu.output_tokens),
              reasoning: telemetryNonNeg(tu.reasoning_output_tokens),
            };
            if (
              total.input === prev.input
              && total.cached === prev.cached
              && total.output === prev.output
              && total.reasoning === prev.reasoning
            ) {
              continue;
            }
            let delta = null;
            if (
              total.input >= prev.input
              && total.cached >= prev.cached
              && total.output >= prev.output
              && total.reasoning >= prev.reasoning
            ) {
              delta = {
                input: total.input - prev.input,
                cached: total.cached - prev.cached,
                output: total.output - prev.output,
                reasoning: total.reasoning - prev.reasoning,
              };
            } else if (p.info.last_token_usage && typeof p.info.last_token_usage === 'object') {
              const lu = p.info.last_token_usage;
              delta = {
                input: telemetryNonNeg(lu.input_tokens),
                cached: telemetryNonNeg(lu.cached_input_tokens),
                output: telemetryNonNeg(lu.output_tokens),
                reasoning: telemetryNonNeg(lu.reasoning_output_tokens),
              };
            }
            prev = total;
            const ts = telemetryParseTs(ev.timestamp);
            if (!delta || ts === null) continue;
            const read = Math.min(delta.cached, delta.input);
            const input = delta.input - read;
            const output = delta.output;
            const thinking = Math.min(delta.reasoning, output);
            if (input === 0 && read === 0 && output === 0) continue;
            const callModel = (typeof p.model === 'string' && p.model) || model || 'Unknown Codex model';
            fileCalls.push({
              timestamp: ts,
              provider: 'codex',
              project: '',
              sessionId: '',
              title: '',
              model: callModel,
              inputTokens: input,
              cacheWrite5mTokens: 0,
              cacheWrite1hTokens: 0,
              cacheReadTokens: read,
              outputTokens: output,
              thinkingTokens: thinking,
              webSearches: 0,
              fast: false,
            });
          }
        }
      }
      if (!sessionId) continue;
      telemetryInsertRecording(reg, 'codex', { id: sessionId, parent, project, title, subagent, calls: fileCalls });
    }
  }
}

export function scanUsageAnalytics(roots = null) {
  const home = os.homedir();
  const cfg = roots || {
    claudeRoot: path.join(home, '.claude', 'projects'),
    agyRoots: [
      path.join(home, '.gemini', 'antigravity-cli', 'brain'),
      path.join(home, '.gemini', 'antigravity', 'brain'),
    ],
    geminiRoot: path.join(home, '.gemini', 'tmp'),
    codexRoots: [
      path.join(home, '.codex', 'sessions'),
      path.join(home, '.codex', 'archived_sessions'),
    ],
  };
  const reg = { calls: [], sessions: new Map(), seen: new Set() };
  const counters = { files: 0, badLines: 0, badFiles: 0 };
  telemetryScanClaude(cfg.claudeRoot, reg, counters);
  telemetryScanAgy(cfg.agyRoots || [], reg, counters);
  telemetryScanGemini(cfg.geminiRoot, reg, counters);
  telemetryScanCodex(cfg.codexRoots || [], reg, counters);
  const agents = telemetryFinish(reg);
  const calls = reg.calls;
  calls.sort((a, b) => a.timestamp - b.timestamp);
  return {
    calls,
    agents,
    files: counters.files,
    badLines: counters.badLines,
    badFiles: counters.badFiles,
  };
}
