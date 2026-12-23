// What the agents' own CLIs announce at start, for the app to announce too: the letter from the
// Claude Code team (`/letter`) and the yearly Codex Recap. Only this machine's CLI state is read
// and nothing is written; the one thing fetched is the latest version of each CLI from the public
// npm registry, for the update notice (`newsUpdate`; `NARON_NO_UPDATE_CHECK=1` turns it off). The
// letter's words come from Claude Code's cached feature flags, so its window and text are always
// Anthropic's. `tools/news-test.mjs` tests it.
// APK build: server.mjs inlines this file, so keep every top-level name unique (`news…`).
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';

/** First versions with `/letter` and with the recap. */
const NEWS_LETTER_VERSION = [2, 1, 352];
const NEWS_RECAP_VERSION = [0, 179, 0];
const NEWS_TEXT_MAX = 4000;

/** Whether `--version` output names at least `min`. */
export function newsVersionAtLeast(output, min) {
  const m = /(\d+)\.(\d+)\.(\d+)/.exec(String(output || ''));
  if (!m) return false;
  for (let i = 0; i < 3; i += 1) {
    if (Number(m[i + 1]) !== min[i]) return Number(m[i + 1]) > min[i];
  }
  return true;
}

function newsReadJson(file) {
  try { return JSON.parse(fs.readFileSync(file, 'utf8')); } catch { return null; }
}

/**
 * Claude Code's letter markup as plain lines: `{claude|text}` styling dropped, a fenced ornament
 * becomes `---`, `**bold**` loses its stars. `[label](https://…)` links stay for the app.
 */
function newsLetterText(raw, name) {
  return String(raw || '')
    .slice(0, NEWS_TEXT_MAX)
    .replace(/```[^\n]*\n[\s\S]*?```/g, '---')
    .replace(/\{name\|([^{}]*)\}/g, (_, fallback) => name || fallback)
    .replace(/\{[a-z]+\|([^{}]*)\}/g, '$1')
    .replace(/\*\*([^*\n]+)\*\*/g, '$1')
    .split('\n').map((line) => line.trim()).join('\n')
    .replace(/\n{3,}/g, '\n\n')
    .trim();
}

/** The computer's username; empty for Termux's generated ones (`u0_a123`), which are no name. */
function newsUsername() {
  let name = '';
  try { name = os.userInfo().username; } catch {}
  return /^u\d+_a\d+$/.test(name) ? '' : name;
}

/** The letter Claude Code is showing now, or null. `version` is `claude --version`'s output. */
export function newsLetter(version, { env = process.env, home = os.homedir(), now = Date.now(), username = newsUsername() } = {}) {
  if (!newsVersionAtLeast(version, NEWS_LETTER_VERSION)) return null;
  const state = newsReadJson(path.join(env.CLAUDE_CONFIG_DIR || home, '.claude.json'));
  if (!state || typeof state !== 'object') return null;
  const flags = { ...state.cachedFeatureFlags, ...state.cachedGrowthBookFeatures };
  const values = Object.values(flags).filter((f) => f && typeof f === 'object');
  // Found by its command name: the flag's own name is a random code name.
  const letter = values.find((f) => f.name === 'letter' && typeof f.pages === 'string'
    && now >= Date.parse(f.from) && now < Date.parse(f.until));
  if (!letter) return null;
  const id = String(letter.id || 'letter').slice(0, 80);
  // Some of the words are only for accounts that hold a grant.
  const held = letter.ifHeld?.id && values.some((f) => f.grantId === letter.ifHeld.id) ? letter.ifHeld.words : null;
  const name = (String(state.oauthAccount?.displayName || '').trim() || username).slice(0, 60);
  const back = [held?.details ?? letter.details, held?.footer ?? letter.footer]
    .map((part) => newsLetterText(part, name)).filter(Boolean).join('\n\n');
  return {
    id: `letter:${id}`,
    agent: 'claude',
    title: 'You\'ve got mail',
    body: 'A letter from the Claude Code team',
    action: 'Open letter',
    seen: state.seenVividSundaeId === letter.id,
    letter: {
      front: newsLetterText(letter.pages, name),
      back,
      claim: typeof letter.link?.label === 'string' ? letter.link.label.slice(0, 60) : '',
    },
  };
}

/** Codex's own rule: at least 10 of the year's sessions, on 5 days or more. */
function newsRecapWorthwhile(codexHome, year) {
  const days = new Set();
  let count = 0;
  const add = (name) => {
    const m = /^rollout-(\d{4})-(\d\d-\d\d)T/.exec(name);
    if (!m || m[1] !== String(year)) return false;
    count += 1;
    days.add(m[2]);
    return count >= 10 && days.size >= 5;
  };
  const list = (dir) => { try { return fs.readdirSync(dir); } catch { return []; } };
  if (list(path.join(codexHome, 'archived_sessions')).some(add)) return true;
  const root = path.join(codexHome, 'sessions', String(year));
  return list(root).some((month) => list(path.join(root, month))
    .some((day) => list(path.join(root, month, day)).some(add)));
}

/** The Codex Recap while Codex offers it (December and January), or null. */
export function newsRecap(version, { env = process.env, home = os.homedir(), now = Date.now() } = {}) {
  if (!newsVersionAtLeast(version, NEWS_RECAP_VERSION)) return null;
  const date = new Date(now);
  // Only the 2026 recap exists; a later one may work differently.
  const year = date.getMonth() === 11 ? date.getFullYear() : date.getMonth() === 0 ? date.getFullYear() - 1 : 0;
  if (year !== 2026) return null;
  const codexHome = env.CODEX_HOME || path.join(home, '.codex');
  if (!newsRecapWorthwhile(codexHome, year)) return null;
  let config = '';
  try { config = fs.readFileSync(path.join(codexHome, 'config.toml'), 'utf8'); } catch {}
  return {
    id: `recap:${year}`,
    agent: 'codex',
    title: `Your ${year} Codex Recap`,
    body: 'Your year in Codex',
    action: 'Watch now',
    seen: new RegExp(`^\\s*(?:tui\\.)?recap_${year}_seen\\s*=\\s*true`, 'm').test(config),
  };
}

/** The npm package each CLI is published as; Settings → Accounts installs and updates from it. */
const NEWS_PACKAGES = { claude: '@anthropic-ai/claude-code', codex: '@openai/codex', kimi: '@moonshot-ai/kimi-code' };
const NEWS_NAMES = { claude: 'Claude Code', codex: 'Codex', kimi: 'Kimi Code' };
const NEWS_LATEST_FRESH_MS = 6 * 3600_000;
const NEWS_LATEST_RETRY_MS = 30 * 60_000;
let newsLatestCache = { at: 0, ok: false, versions: {} };

/** `x.y.z` of a version string as numbers, or null. */
function newsTriplet(text) {
  const m = /(\d+)\.(\d+)\.(\d+)/.exec(String(text || ''));
  return m ? [Number(m[1]), Number(m[2]), Number(m[3])] : null;
}

/**
 * The latest stable version of each CLI (`{claude, codex, kimi}`, whatever could be read), asked of
 * the npm registry at most every six hours (half an hour after a failure). Sends nothing about the
 * user. `{}` when the check is turned off.
 */
export async function newsLatest({ env = process.env, now = Date.now(), fetchJson = newsFetchJson } = {}) {
  if (env.NARON_NO_UPDATE_CHECK === '1') return {};
  const age = now - newsLatestCache.at;
  if (age < (newsLatestCache.ok ? NEWS_LATEST_FRESH_MS : NEWS_LATEST_RETRY_MS) && newsLatestCache.at) return newsLatestCache.versions;
  const versions = {};
  await Promise.all(Object.entries(NEWS_PACKAGES).map(async ([agent, name]) => {
    try {
      const version = (await fetchJson(`https://registry.npmjs.org/${name}/latest`))?.version;
      if (newsTriplet(version) && !/-/.test(version)) versions[agent] = version;
    } catch {}
  }));
  newsLatestCache = { at: now, ok: Object.keys(versions).length === Object.keys(NEWS_PACKAGES).length, versions };
  return versions;
}

async function newsFetchJson(url, headers = {}) {
  const res = await fetch(url, { headers: { accept: 'application/json', 'user-agent': 'Naron', ...headers }, signal: AbortSignal.timeout(8000) });
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  return res.json();
}

/** Card locations of agy's TUI NUX cards (`showableNux` locations 10 and 12). */
const NEWS_NUX_LOCATIONS = new Set(['CASCADE_NUX_LOCATION_MANAGER_BOTTOM_LEFT', 'CASCADE_NUX_LOCATION_CHAT_PANEL_BANNER']);
const NEWS_NUX_URL = 'https://daily-cloudcode-pa.googleapis.com/v1internal/cascadeNuxes?page_size=1000';
const newsText = (v) => (typeof v === 'string' ? v.trim() : '');

function newsHttpUrl(raw) {
  try {
    const u = new URL(raw);
    return u.protocol === 'https:' || u.protocol === 'http:' ? u.href.slice(0, 2000) : null;
  } catch { return null; }
}

/**
 * The NUX cards agy's TUI shows (`showableNux`), mapped to news items `nux:<uid>`. Already
 * dismissed UIDs in agy's `nux_state.json` and expired or non-CLI cards are left out.
 */
export function newsAgyNuxList(payload, { dismissed = [], version = '', now = Date.now() } = {}) {
  const raw = Array.isArray(payload?.cascadeNuxes) ? payload.cascadeNuxes : Array.isArray(payload?.cascade_nuxes) ? payload.cascade_nuxes : [];
  const gone = new Set(dismissed.map(String));
  const today = new Date(now).toISOString().slice(0, 10);
  const out = [];
  for (const item of raw) {
    if (!item || typeof item !== 'object') continue;
    const uid = Number.isInteger(item.uid) ? String(item.uid) : /^\d+$/.test(newsText(item.uid)) ? newsText(item.uid) : '';
    if (!uid || gone.has(uid)) continue;
    const locOk = typeof item.location === 'string' ? NEWS_NUX_LOCATIONS.has(item.location) : item.location === 10 || item.location === 12;
    if (!locOk) continue;
    const trig = item.trigger;
    if (trig !== undefined && trig !== null && trig !== 0 && trig !== '' && trig !== 'NUX_TRIGGER_UNSPECIFIED') continue;
    const title = newsText(item.title);
    const body = newsText(item.body);
    if (!title && !body) continue;
    const f = item.filter && typeof item.filter === 'object' ? item.filter : {};
    if (Array.isArray(f.clients) && f.clients.length && !f.clients.includes('NUX_CLIENT_ANTIGRAVITY')) continue;
    if (Array.isArray(f.subclients) && f.subclients.length && !f.subclients.includes('cli')) continue;
    const exp = newsText(f.expirationDate).slice(0, 10);
    if (/^\d{4}-\d{2}-\d{2}$/.test(exp) && today > exp) continue;
    const minV = newsTriplet(f.versionFilter?.minVersion);
    if (minV && newsTriplet(version) && !newsVersionAtLeast(version, minV)) continue;
    const url = newsHttpUrl(newsText(item.learnMoreUrl || item.learn_more_url));
    const more = newsText(item.learnMoreButtonText || item.learn_more_button_text);
    out.push({
      id: `nux:${uid}`,
      agent: 'agy',
      title: (title || 'Antigravity').slice(0, 200),
      body: body.slice(0, NEWS_TEXT_MAX),
      action: url ? more || 'Learn more' : 'Got it',
      seen: false,
      url,
    });
  }
  return out;
}

/**
 * Reads agy's own OAuth access token (never refreshes or writes it) and asks agy's Cloud Assist
 * list endpoint once, read-only, for the NUX cards it would show in its TUI. Returns null when
 * the token is missing/expired or the fetch fails (`[]` means fetched: no pending cards).
 */
export async function newsAgyNuxes({ version = '', env = process.env, home = os.homedir(), now = Date.now(), fetchJson = newsFetchJson } = {}) {
  try {
    const dir = path.join(home, '.gemini', 'antigravity-cli');
    const cred = newsReadJson(path.join(dir, 'antigravity-oauth-token-unified'));
    const token = newsText(cred?.token?.access_token);
    if (!token || /\s/.test(token)) return null;
    const expRaw = cred?.token?.expiry;
    if (typeof expRaw === 'string' && expRaw) {
      const expMs = Date.parse(expRaw.replace(/(\.\d{3})\d+/, '$1'));
      if (Number.isFinite(expMs) && expMs <= now) return null;
    }
    const state = newsReadJson(path.join(dir, 'cache', 'nux_state.json'));
    const dismissed = Array.isArray(state?.dismissed) ? state.dismissed : [];
    const triplet = newsTriplet(version) || [1, 0, 0];
    const headers = {
      authorization: `Bearer ${token}`,
      'user-agent': `antigravity/cli/${triplet.join('.')}`,
      'accept-encoding': 'identity',
    };
    if (!cred.auth_method || cred.auth_method === 'consumer') headers['x-aicode-account-track'] = 'consumer';
    const payload = await fetchJson(NEWS_NUX_URL, headers);
    if (!payload || typeof payload !== 'object') return null;
    return newsAgyNuxList(payload, { dismissed, version, now });
  } catch { return null; }
}

/**
 * The notice that an agent's CLI has a newer version, or null. `installed` is `--version`'s output,
 * `latest` the newest version. The id carries the version, so closing the card keeps it away only
 * until the next release.
 */
export function newsUpdate(agent, installed, latest) {
  const mine = newsTriplet(installed);
  const newest = newsTriplet(latest);
  if (!NEWS_NAMES[agent] || !mine || !newest || newsVersionAtLeast(installed, newest)) return null;
  return {
    id: `update:${agent}:${newest.join('.')}`,
    agent,
    title: `${NEWS_NAMES[agent]} ${newest.join('.')} is out`,
    body: `You have ${mine.join('.')}. You can update it in Settings → Accounts.`,
    action: 'Open Accounts',
  };
}

/** The CLI arguments that show an item in its agent's own TUI, or null for an unknown one. */
export function newsArgs(id) {
  if (id === 'letter') return { backend: 'claude', args: ['/letter'] };
  return null;
}
