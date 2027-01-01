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
