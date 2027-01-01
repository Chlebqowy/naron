// Local adapter for acrux-core. Stable provider IDs take precedence over bridge IDs.
import fs from 'node:fs';
import path from 'node:path';
import os from 'node:os';

function chatFile(key) {
  const root = process.env.ACRUX_CHAT_DIR || path.join(os.homedir(), '.acrux', 'chats');
  return path.join(root, Buffer.from(key).toString('hex') + '.json');
}
function readChat(key) {
  try { return JSON.parse(fs.readFileSync(chatFile(key), 'utf8')); }
  catch (e) { if (e.code !== 'ENOENT') throw e; }
}
export function chatVisible(s) {
  try {
    const local = s.backend + ':' + s.id;
    const native = s.claudeSessionId || s.codexThreadId || s.kimiAcpSessionId || s.id;
    const key = s.backend + ':' + native;
    let chat = readChat(key);
    if (!chat) {
      const prior = key !== local && readChat(local);
      const rule = prior?.rule ?? readChat('@naron')?.rule ?? 'public';
      chat = {key, origin:'naron', title:s.title || '', rule};
      const dest = chatFile(key);
      fs.mkdirSync(path.dirname(dest), {recursive:true, mode:0o700});
      try { fs.writeFileSync(dest, JSON.stringify(chat), {flag:'wx',mode:0o600}); }
      catch (e) { if (e.code !== 'EEXIST') throw e; chat = readChat(key); }
    }
    const rule = chat.rule;
    if (rule === 'public') return true;
    if (Array.isArray(rule?.whitelist)) return rule.whitelist.includes('naron');
    return Array.isArray(rule?.blacklist) && !rule.blacklist.includes('naron');
  } catch (error) { console.warn('Cannot read chat visibility:', error.message); return false; }
}

/** Extra env for agent CLIs on Termux. Claude Code needs $SHELL to be bash or zsh, but Termux
 * sessions started by another app have none or `$PREFIX/bin/login`; the override applies only to
 * agent commands, never to the user's own shells. USE_BUILTIN_RIPGREP=0 makes the native Claude
 * build use Termux's `rg` (install-claude.sh links it into the JS build's vendor folder). */
export function termuxAgentEnv() {
  const prefix = process.env.PREFIX || '/data/data/com.termux/files/usr';
  const shell = process.env.SHELL || '';
  const shellOk = /\/(bash|zsh)$/.test(shell) && fs.existsSync(shell);
  const binDir = `${prefix}/bin`;
  const pathParts = String(process.env.PATH || '').split(':').filter(Boolean);
  return {
    USE_BUILTIN_RIPGREP: '0',
    PATH: pathParts.includes(binDir) ? pathParts.join(':') : [binDir, ...pathParts].join(':'),
    ...(shellOk ? {} : { SHELL: `${binDir}/bash` }),
  };
}

