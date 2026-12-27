// The host side of the Git tab's Issues and Pull requests modes (`forge:*`, see
// tools/protocol-notes.md "Issues and pull requests"). It finds out which GitHub or GitLab
// repository a folder belongs to and runs single API requests through the official `gh` and `glab`
// CLIs, which hold the sign-in. No token ever passes through here. Without a signed-in CLI, public
// repositories can still be read. Acrux does the same in src/orbit/forge.rs.

// APK build: server.mjs inlines this file, so keep every top-level name unique (`forge…`) and import
// only what server.mjs imports too.
import fs from 'node:fs';
import path from 'node:path';
import { execFile } from 'node:child_process';

const FORGE_LIMIT = 16 * 1024 * 1024;
const FORGE_BLOB_LIMIT = 2 * 1024 * 1024;

/** Runs a program (never a shell) and resolves with its output, also when it fails. */
export function forgeRun(cmd, args, { input = '', cwd, timeout = 30000 } = {}) {
  return new Promise((resolve) => {
    const env = { ...process.env, GIT_TERMINAL_PROMPT: '0', GH_PROMPT_DISABLED: '1', NO_PROMPT: '1', NO_COLOR: '1', GH_NO_UPDATE_NOTIFIER: '1' };
    const child = execFile(cmd, args, { cwd, env, timeout, maxBuffer: FORGE_LIMIT, encoding: 'buffer', windowsHide: true }, (error, stdout, stderr) => {
      resolve({ ok: !error, missing: error?.code === 'ENOENT', out: stdout || Buffer.alloc(0), err: String(stderr || '').trim() });
    });
    child.stdin?.on('error', () => {});
    child.stdin?.end(input);
  });
}

const forgeValidHost = (host) => /^[a-z0-9]([a-z0-9.-]*[a-z0-9])?(:\d+)?$/i.test(host);
const forgeValidSlug = (slug) => slug.length < 300 && /^[\w.-]+(\/[\w.-]+)+$/.test(slug) && !slug.split('/').some((part) => part === '.' || part === '..');

/** `{host, slug}` of a remote or web address, or of `owner/name` (on `fallbackHost`); else null. */
export function forgeParseRepo(text, fallbackHost = 'github.com') {
  let s = String(text || '').trim();
  let host = '';
  let slug = '';
  const url = /^(?:https?|ssh|git):\/\/(?:[^@/]*@)?([^/]+)\/(.+)$/i.exec(s);
  const scp = /^(?:[\w.-]+@)([\w.-]+):(?!\/\/)(.+)$/.exec(s);
  if (url) {
    host = /^ssh:/i.test(s) ? url[1].replace(/:\d+$/, '') : url[1];
    slug = url[2];
  } else if (scp) {
    [, host, slug] = scp;
  } else {
    s = s.replace(/^\/+/, '');
    const [first, ...rest] = s.split('/');
    if (first.includes('.') && rest.length >= 2 && forgeValidHost(first)) [host, slug] = [first, rest.join('/')];
    else [host, slug] = [fallbackHost, s];
  }
  // A web address of an issue, a branch… still names its repository.
  slug = slug.replace(/[?#].*$/, '').replace(/\/-\/.*$/, '').replace(/\/+$/, '').replace(/\.git$/, '').replace(/^\/+/, '');
  // An SSH alias such as github.com-work signs in with another key on the same server.
  if (/^(ssh\.)?github\.com/i.test(host)) host = 'github.com';
  if (host === 'github.com') slug = slug.split('/').slice(0, 2).join('/');
  host = host.toLowerCase();
  return forgeValidHost(host) && forgeValidSlug(slug) ? { host, slug } : null;
}

async function forgeSignedIn(cli, host) {
  // `gh auth token` only reads what is stored. The output is dropped.
  const res = cli === 'gh'
    ? await forgeRun('gh', ['auth', 'token', '--hostname', host], { timeout: 10000 })
    : await forgeRun('glab', ['auth', 'status', '--hostname', host], { timeout: 15000 });
  return { installed: !res.missing, signedIn: res.ok };
}

async function forgeGit(dir, args) {
  const res = await forgeRun('git', ['-C', dir, ...args], { timeout: 60000 });
  return { ...res, text: res.out.toString('utf8').trim() };
}

/** `forge:repo`: the checkout and server repository of a folder, or of what the person typed. */
export async function forgeRepo(cwd, typed, resolveDir) {
  typed = String(typed || '').trim();
  let dir = resolveDir(cwd);
  let wanted = null;
  if (typed) {
    const asDir = resolveDir(typed, cwd);
    const looksLikePath = /^[~/.\\]|^[a-z]:[\\/]/i.test(typed);
    if (looksLikePath || (fs.existsSync(path.join(asDir, '.git')) && !/:\/\//.test(typed))) {
      if (!fs.existsSync(asDir)) return { error: `There is no folder ${asDir}` };
      dir = asDir;
    } else {
      wanted = typed;
    }
  }
  const top = await forgeGit(dir, ['rev-parse', '--show-toplevel']);
  let root = top.ok ? top.text : '';
  const remotes = [];
  let branch = '';
  if (root) {
    const [names, head] = await Promise.all([forgeGit(root, ['remote']), forgeGit(root, ['symbolic-ref', '--short', 'HEAD'])]);
    branch = head.ok ? head.text : '';
    for (const name of names.text.split('\n').filter(Boolean)) {
      const url = await forgeGit(root, ['remote', 'get-url', '--', name]);
      const repo = url.ok ? forgeParseRepo(url.text) : null;
      // A path on this computer isn't a server.
      if (repo && /[:]/.test(url.text) && !/^file:/i.test(url.text)) remotes.push({ name, ...repo });
    }
  }
  const origin = remotes.find((r) => r.name === 'origin') || remotes[0];
  let repo = origin || null;
  if (wanted) {
    repo = forgeParseRepo(wanted, origin?.host);
    if (!repo) return { error: `“${wanted}” is not a folder, an owner/name or a repository address` };
    const here = remotes.some((r) => r.host === repo.host && r.slug.toLowerCase() === repo.slug.toLowerCase());
    if (!here) [root, branch] = ['', ''];
  } else if (!root) {
    return { error: 'Not a git repository' };
  }
  const out = { root, branch, host: '', slug: '', provider: 'github', remotes: [], signedIn: false, cliInstalled: false };
  if (!repo) return out;
  let provider = /(^|\.)github\./.test(repo.host) ? 'github' : 'gitlab';
  let auth = await forgeSignedIn(provider === 'github' ? 'gh' : 'glab', repo.host);
  if (provider === 'gitlab' && !auth.signedIn && !/gitlab/.test(repo.host)) {
    // A GitHub Enterprise server can have any name; `gh` knows the ones it is signed in to.
    const gh = await forgeSignedIn('gh', repo.host);
    if (gh.signedIn) [provider, auth] = ['github', gh];
  }
  return {
    ...out,
    provider,
    host: repo.host,
    slug: repo.slug,
    remotes: [...new Set(remotes.map((r) => `${r.host}/${r.slug}`))].filter((r) => r !== `${repo.host}/${repo.slug}`),
    signedIn: auth.signedIn,
    cliInstalled: auth.installed,
  };
}

/** Only what the two lists, one item with its diff, and posting a review need. */
export function forgeAllowed(provider, method, path) {
  if (typeof path !== 'string' || path.length > 4000 || /[\s\\\0#]/.test(path) || /(^|\/)(\.|%2e){1,2}(\/|$|\?)/i.test(path)) return false;
  const [route] = path.split('?');
  const gitlab = provider === 'gitlab';
  if (method === 'POST') {
    return gitlab ? /^projects\/[^/]+\/merge_requests\/\d+\/(discussions|notes)$/.test(route) : /^repos\/[^/]+\/[^/]+\/pulls\/\d+\/reviews$/.test(route);
  }
  if (method !== 'GET') return false;
  return gitlab
    ? /^projects\/[^/]+\/((issues|merge_requests)(\/\d+(\/(notes|diffs))?)?|repository\/files\/[^/]+\/raw)$/.test(route)
    : route === 'search/issues' || /^repos\/[^/]+\/[^/]+\/((issues|pulls)\/\d+(\/(comments|reviews|files))?|compare\/[^/]+|contents\/.+)$/.test(route);
}

function forgeProblem(provider, text, status, fallback) {
  let detail = '';
  try {
    const v = JSON.parse(text);
    const more = Array.isArray(v.errors) ? v.errors.map((e) => (typeof e === 'string' ? e : e.message)).filter(Boolean).join('; ') : '';
    const main = typeof v.message === 'string' ? v.message : v.message ? JSON.stringify(v.message) : v.error || '';
    detail = [main, more].filter(Boolean).join(': ');
  } catch {}
  const server = provider === 'gitlab' ? 'GitLab' : 'GitHub';
  if (status === 404) return `${server} doesn't have this, or your account can't see it`;
  if (status === 401) return `${server} refused the sign-in. Run \`${provider === 'gitlab' ? 'glab' : 'gh'} auth login\` again.`;
  return detail ? `${server}: ${detail}` : fallback || `${server} answered with an error${status ? ` (${status})` : ''}`;
}

/** `forge:call`: one API request. `{data}` or `{error}`. */
export async function forgeCall(msg, { run = forgeRun, get = fetch } = {}) {
  const provider = msg.provider === 'gitlab' ? 'gitlab' : 'github';
  const host = String(msg.host || '');
  const method = String(msg.method || 'GET');
  if (!forgeValidHost(host) || !forgeAllowed(provider, method, msg.path)) return { error: 'This request is not allowed' };
  const cli = provider === 'gitlab' ? 'glab' : 'gh';
  const args = ['api', '--hostname', host, '--method', method];
  if (msg.raw && provider === 'github') args.push('--header', 'Accept: application/vnd.github.raw+json');
  if (msg.body) args.push('--header', 'Content-Type: application/json', '--input', '-');
  args.push(msg.path);
  const res = await run(cli, args, { input: msg.body ? JSON.stringify(msg.body) : '' });
  let { ok, out } = res;
  let status = Number(/HTTP (\d{3})/.exec(res.err)?.[1]) || 0;
  let fallback = res.err.split('\n')[0];
  const signedOut = res.missing || (!ok && (/auth login|not logged|authentication|GH_TOKEN|GITLAB_TOKEN/i.test(res.err) || status === 401));
  if (signedOut && method === 'GET') {
    const base = provider === 'gitlab' ? `https://${host}/api/v4` : host === 'github.com' ? 'https://api.github.com' : `https://${host}/api/v3`;
    try {
      const answer = await get(`${base}/${msg.path}`, {
        headers: { 'User-Agent': 'git-client', Accept: msg.raw && provider === 'github' ? 'application/vnd.github.raw+json' : 'application/json' },
        signal: AbortSignal.timeout(20000),
      });
      out = Buffer.from(await answer.arrayBuffer());
      [ok, status, fallback] = [answer.ok, answer.status, ''];
      if (status === 403 || status === 429) return { error: `The server limits requests without an account. Run \`${cli} auth login\`.` };
    } catch (err) {
      return { error: `Could not reach ${host}: ${err.cause?.code || err.message}` };
    }
  } else if (signedOut) {
    return { error: res.missing ? `Install \`${cli}\` and run \`${cli} auth login\` on the host first` : `Run \`${cli} auth login\` on the host first` };
  }
  if (!ok) return { error: forgeProblem(provider, out.toString('utf8'), status, fallback), status };
  if (msg.raw) {
    if (out.length > FORGE_BLOB_LIMIT || out.includes(0)) return { error: 'Binary or oversized file cannot be shown in Diff viewer.' };
    return { data: out.toString('utf8') };
  }
  const text = out.toString('utf8').trim();
  try {
    return { data: text ? JSON.parse(text) : null };
  } catch {
    return { error: 'The server sent something that is not JSON' };
  }
}
