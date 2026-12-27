// Read-only turns: what a prompt sent with `readOnly` may do, whatever the chat's mode is. It can
// read the project and use the web, but not change files or run anything. The car's prompts are sent
// this way, as nobody can look at an edit while driving. The mode itself stays as it was.
// APK build: server.mjs inlines this file, so keep every top-level name unique (`readOnly…`).

/**
 * Launch flags for Claude: the other tools don't exist then, not even in the user's own settings or
 * MCP servers. Reading outside the folder still asks, which [`readOnlyAllows`] refuses.
 */
export const readOnlyClaudeArgs = [
  '--tools', 'Read,Glob,Grep,WebSearch,WebFetch,AskUserQuestion,TodoWrite',
  '--allowedTools', 'WebSearch,WebFetch',
  '--strict-mcp-config',
];

/** Flags for `codex exec`, beside `--sandbox read-only`. MCP servers would run outside the sandbox. */
export const readOnlyCodexArgs = ['-c', 'tools.web_search=true', '-c', 'mcp_servers={}'];

const readOnlyWebTools = /^(web_?search|web_?fetch|search_web|fetch(_?url)?|read_url(_content)?)$/i;

/** Whether a tool an agent asks for may run in a read-only turn: only the web. */
export function readOnlyAllows({ kind, name } = {}) {
  if (kind && !['fetch', 'search', 'other'].includes(kind)) return false;
  return kind === 'fetch' || readOnlyWebTools.test(String(name || ''));
}

/** The answer that refuses an ACP permission request. */
export function readOnlyRefusal(options) {
  const deny = (Array.isArray(options) ? options : []).find((o) => o?.kind === 'reject_once');
  return deny ? { outcome: 'selected', optionId: deny.optionId } : { outcome: 'cancelled' };
}
