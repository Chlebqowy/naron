import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { chatVisible } from '../bridge/acrux-backend-termux.mjs';
const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'visibility-'));
process.env.ACRUX_CHAT_DIR = dir;
const write = (key,rule) => fs.writeFileSync(path.join(dir,Buffer.from(key).toString('hex')+'.json'),JSON.stringify({key, rule}));
try {
  const s = {backend:'codex',id:'bridge'};
  assert(chatVisible(s));
  write('codex:thread',{whitelist:['game.chess']});
  s.codexThreadId = 'thread';
  assert(!chatVisible(s));
  write('codex:thread',{blacklist:['acrux']});
  assert(chatVisible(s));
  write('@naron','hidden');
  assert(!chatVisible({backend:'agy',id:'new'}));
} finally { fs.rmSync(dir,{recursive:true}); }
