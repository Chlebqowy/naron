# Naron bridge WebSocket protocol (reference for native clients)

Written 2026-11-27 for `core/naron-proto` (PLAN-egui-android.md P1). S = `bridge/server.mjs`,
B = `web/src/api/bridgeClient.ts`, A = `web/src/App.tsx`, T = `web/src/types.ts`. Line numbers
drift: search for the quoted names. `/ws/tui` (PTY) is out of scope.

## 1. Connection
- Port 8787 (`NARON_PORT`). Main socket: `ws://host:port/ws?token=<tok>` (S:4184, B:41).
- Auth optional (only with `NARON_TOKEN`/`--token`, S:3299): `Authorization: Bearer <tok>`
  or `?token=`. Failure = raw HTTP 401 + socket destroyed (not JSON). `GET /health` is public.
- No client hello. On connect the server sends `bridge:hello` (S:4486), then unsolicited:
  `local:status` (PC), `models:list`, `usage:limits`, `bridge:versions`, `bridge:*_error`, `auth:status`.
- Request/reply: client adds `reqId` ("r-1"...); only the direct reply echoes it. `bridge:error
  {message, reqId}` with a matching reqId = that request failed. Unknown type -> `bridge:error`.
- No keepalive. Web client reconnects every 4.5 s (no backoff) and gets a fresh `bridge:hello`.
- **Everything is broadcast to every client** (`acp.broadcast`, S:1953): filter by `sessionId`.
- Text JSON frames only, no batching.

## 2. Client -> server (chat tab)
| type | fields | direct reply | broadcasts |
|---|---|---|---|
| `session:new` | `cwd?, title?, backend? (agy/claude/codex/local), mode?, model?, effort?` | `session:created {session}` | `sessions:list` |
| `session:prompt` | `sessionId, text, backend?` | `session:prompt_result {result:{stopReason}}` **only when the turn ends** (≤600 s) | `acp:prompt_started`, `acp:update`*, `acp:permission_request`, `session:usage`, `acp:prompt_finished`, `sessions:list` |
| `session:cancel` | `sessionId` | `session:cancelled` | `acp:prompt_finished` |
| `permission:respond` | `rpcId` (echo exactly: number for agy, string for claude), `optionId?`, `cancelled?`, `answers?: {question: label}` | `permission:ack` | `acp:permission_resolved` |
| `session:history` | `sessionId` | `session:history {sessionId, events:[{ts, update}], streaming}` (last 1500; `streaming` optional for older bridges) | - |
| `session:rename` | `sessionId, title` (≤80) | `session:renamed` | `sessions:list` |
| `session:delete` | `sessionId` or `sessionIds[]` | `session:deleted {sessionIds}` | `sessions:list` |
| `session:set_mode` / `set_model` / `set_effort` | `sessionId, modeId / modelId / effort, backend?` | `session:mode_updated` ... | `sessions:list` |
| `session:set_cwd` | `sessionId?, cwd, createNew?, backend?` | `session:cwd_updated {session, cwd}` | `sessions:list` |
| `fs:list_dirs` | `path?, baseCwd?, includeFiles?` | `fs:dirs {cwd, parent, home?, dirs:[{name,path}], files?, error?}` | - |
| `file:read_bytes` / `file:write_bytes` | `path`, `cwd` (+ `contentBase64` to write) | `file:content {path, contentBase64}` / `file:saved` | Hex mode; same size limits as `file:read` / `file:write`. |
| `file:trash` | `path` (absolute bridge file path) | `file:trashed {path, trashPath}` | Moves to a unique subdirectory of `~/.naron-trash`. |
| `versions:refresh` / `usage:refresh` | - | `bridge:versions` / `usage:limits` | same |
| `skills:list` | `backend, cwd` | `skills:list {skills:[{name,description,path,project}]}` | Scans the active project and bridge user's skill roots. |

| `shell:complete` | `line, cwd, shellId?, bash?` | `shell:complete {start, items:[{label, kind, insert}]}` | Feature `shellComplete`. Completes the end of `line` in the folder that shell is in; `insert` replaces it from UTF-8 byte `start`. |
| `tasks:list` | `cwd, shellId?, bash?` | `tasks:list {dir, name, file, error, tasks:[{name, command, own}]}` | Feature `tasks`. Detected commands under the project's `.agents/tasks.json` (`own`). When `shellId` is a string (`""` for the primary shell), the bridge checks that shell's live folder before falling back to `cwd`. Acrux hosts it too (using `cwd`). |

Prompt to an unknown session id creates a session. Modes: claude `auto|manual|accept-edits|plan`;
codex `workspace-write|read-only|danger-full-access`; local `chat|coder-verify`; agy: its own list.
Effort: free string, default `medium`. Secondary types (logs, fs:create, setup/install, file:*,
cmd:exec, sync:*, cloud:*, auth:*, claude:rc_*, pairing) live at S:4628-5470.

## 3. Server -> client
- `bridge:hello`: `version, bridgeBuildTag, versionInfo, host, platform, *Available, *Error,
  sessions:[SessionMeta], pendingPermissions:[Permission], usageLimits, availableModelsByBackend`.
- `sessions:list {sessions}`: full replacement, sorted by `updatedAt` desc.
- `models:list {backend, models}`, `usage:limits {limits:{<backend>:{pct5h, pct7d (0..1|null),
  tokens5h, tokens7d, exact, exact5h, exact7d, calibrated, resets5hAt, resets7dAt (ms|null),
  limitHit, limitResetsAt, limitMessage, noLimits}}, updatedAt}`.
- `session:usage {sessionId, usage:{inputTokens, outputTokens, cacheReadTokens?, costUsd?,
  contextWindow?, durationMs?, tokensPerSec?, total*, turns}}`.
- Turn: `acp:prompt_started {sessionId, text}` (also to the sender: dedupe the optimistic
  message), `acp:phase {sessionId, phase: launching|thinking}` (local backend only),
  `acp:update {sessionId, update}`, `acp:prompt_finished {sessionId, stopReason}`.
- Queue (`bridge:hello.promptQueue`): a `session:prompt` during a turn is queued, and
  `acp:queue {sessionId, queued:[text]}` carries the whole queue on every change (also sent after
  `session:history`). Queued prompts are saved per session in `sessions.json` (`queued:[text]`);
  after a restart, `session:history` replays `acp:queue` and auto-drains the saved queue once the
  session reconnects while idle. Claude takes the message in after its current tool step, inside
  the same turn; other agents start it when the turn ends. Either way `acp:prompt_started` marks
  the moment it joins the transcript. `session:cancel` drops the queue.
- `acp:update.update.sessionUpdate`:
  - `user_message {content.text}`: history replay only.
  - `agent_message_chunk` / `agent_thought_chunk {content.text}`: append-only text.
  - `tool_call {toolCallId, title, kind?, status, rawInput?, parentToolCallId?}`.
  - `tool_call_update {toolCallId, status, rawOutput?, title?}`: claude sends no title/kind, so
    upsert by id.
  - `subagent_message {parentToolCallId, content.text}`.
  - `plan {entries:[{content, status}]}`.
  - `files_changed {files:[absolute path]}`: files the turn's shell commands changed, just before
    `acp:prompt_finished`.
  - Other kinds (e.g. `available_commands_update`): ignore.
- `acp:permission_request {permission}`: `{rpcId, sessionId, backend?, kind?: tool|question,
  toolCall:{toolCallId, title, kind?, rawInput?}, options:[{optionId, name, kind}],
  questions?:[{question, header?, multiSelect?, options:[{label, description?}]}], suggestions?,
  createdAt}`. Claude tool options: `allow_once` Allow, `allow_always` Always allow (only with
  suggestions), `reject_once` Deny. Question: options `answer` / `reject_once`; answer with
  `optionId:'answer', answers:{question: label}` (multi-select: comma-joined labels).
- `acp:permission_resolved {rpcId, outcome}`: dismiss that card (no sessionId).
- `bridge:error {message, reqId?}`, `bridge:restarting`, `bridge:log`, `acp:notification` (ignore).
- SessionMeta: `id` (`claude-…`, `codex-…`, `local-…`, agy raw), `backend` (else from the id
  prefix), `title, customTitle, cwd, mode, effort, model, availableModes:[{id,name}],
  availableModels:[{modelId|id,name}], usage, totals, createdAt, updatedAt, eventCount`.

## 4. Web chat fold (reimplement this; T:107-165, A:386-1345)
- ChatMessage `{id, role user|assistant|system, text, thinking?, toolCalls?, timestamp,
  streaming?, phase?, error?}`; ToolCallItem `{id, title, kind?, status pending|in_progress|
  completed|failed, input?, output?, parentId?, agentText?}` (input/output: string as is, else
  pretty JSON); steps `[{title, status}]` replaced by each `plan`.
- user_message: close the last message, push a user message.
- chunks: append to the last streaming assistant message (`text` or `thinking`), else start one.
- tool_call / tool_call_update: upsert by id into the last streaming assistant message (create
  one if none); defaults title "Tool call", status in_progress; update replaces only present
  fields; `parentId` only on create. The UI nests by parentId.
- subagent_message: find the tool call `parentToolCallId` in the last 4 messages, append to
  `agentText` (joined with a blank line).
- prompt_started: streaming on; unless it matches our own just-sent text (10 s), push user +
  empty streaming assistant (`phase` launching for local, else thinking).
- prompt_finished: streaming off on the last message, clear phase.
- Send: optimistic user + placeholder, `session:new` if needed, `session:prompt`; error -> mark
  the last message. Switch session: clear, `session:history`, replay through the same fold.
  Stop: `session:cancel`. Usage is kept per backend.
- The web fold does NOT filter by sessionId; the Rust client must.

## 5. Sol (`~/Projects/sol/src/orbit/remote.rs`, uncommitted, read only)
Server half = a mini bridge for phones; client half = hand-rolled WS framing (no
fragmentation/ping): don't reuse, use tokio-tungstenite. Its request shapes match; it lacks
reqId, backend on new/prompt, rename/delete/effort/cwd, subagent/parentToolCallId/rawInput,
questions/answers, sessionId filtering, reconnect, history replay. Pure helpers in
`acp/protocol.rs` (status/kind parsing, `extract_content_text`) are fine to borrow.

## 6. Gotchas
- Never await `session:prompt` on the UI path; drive the UI from the broadcast events.
- A failed prompt: `acp:prompt_finished {stopReason:'error'}` then `bridge:error` with its reqId.
- `rpcId` type varies: keep it as a JSON value and echo it.
- `rawOutput` may be a string or an array of content blocks; `rawInput` is an object.
- Claude cancel may finish with `error` or `end_turn`.
- History is the bridge's own event log (≤1500 events); unknown id -> `events: []`.

## 7. Cloud, setup sync, Claude RC, auth, pairing (`core/naron-proto/src/sync.rs`)
Request builders in `request.rs`, typed events in `ServerEvent` (all replies carry the request's `reqId`).
- Cloud (`~/.naron-cloud[-locations/<id>]/conversations/<id>.json`, a git repo per location):
  `cloud:init` -> `cloud:inited {ok, location{id,name,rootDir,branch,repoUrl}, log, conversations}`;
  `cloud:status|sync` -> `cloud:result {action, ok, log, conversations}`; `cloud:list {locationId?}` ->
  `cloud:list {ok, conversations:[meta]}`; `cloud:save {id,title,backend,cwd,messages,locationId,name,
  localPath,repoUrl,branch,autoPush}` -> `cloud:saved {ok, conversation, conversations, log}` (ok=false
  means saved locally but push failed; messages capped to the last 500); `cloud:load {id,locationId,
  localPath}` -> `cloud:loaded {conversation}` or `bridge:error` (not found).
- Setup sync (agent config dirs `~/.claude|.gemini|.codex` via git): `sync:status|pull|push {repoUrl,
  branch,geminiBranch,syncGemini,baseAgent,targets,message?}` -> `sync:result {action, ok, log}` (+
  `initialized, remote, branch, dirty` on status); `sync:merge_branch {repoUrl, baseAgent, baseBranch,
  otherBranch, direction, targets}` -> `sync:branch_result {direction, otherBranch, ok, log, conflicts?}`;
  `sync:all` -> `sync:all_result {ok, summary, details, conversations}` plus a `sync:auto_report`
  broadcast (same shape, only if `summary` non-empty; the bridge also sends it after auto-syncs).
- `sync:configure {autoSyncCloud, autoSyncAgentSetup, cloudRepoUrl, cloudBranch, cloudLocations,
  activeCloudLocationId, setupRepoUrl, claudeBranch, geminiBranch, syncGemini, setupBaseAgent,
  setupTargets}` (every field optional) -> `sync:configured {ok, syncDefaults, config}`. `syncDefaults`
  is also in `bridge:hello`; the web adopts it only when its own cloud config has no repo yet.
- Claude Remote Control (PC only; Termux answers `bridge:error`): `claude:rc_start {cwd?}`,
  `claude:rc_stop`, `claude:rc_status` -> `claude:rc_status {rc:{available,running,url,log}}` (reply and
  broadcast while the log/URL changes).
- `auth:status` -> `auth:status {authStatus:{agy,claude,codex,local}}`; `bridge:pairing_info` ->
  `bridge:pairing_info {pairing}`; `bridge:update_files {files:{name:base64}, buildTag}` (Termux only) ->
  `bridge:update_started {written, buildTag}` then the bridge exits and restarts.
- `setup:install_agy|claude|codex` (existing `setup_install`) -> `setup:accepted`; progress is broadcast:
  `setup:started {target?, update?}`, `setup:log {text}`, `setup:done {target, ok, exitCode,
  <target>Available}`; `setup:update {target}` behaves the same with `update:true`.
  Every installer (and `termux-setup.sh`) takes one shared lock (`setup.lock` in the launcher folder (`$NARON_HOME`)), so a second
  one exits at once with "Another Naron setup is already running" (code 75) and leaves the status file
  alone. `setup:status` -> `setup:status {status, alive, interrupted}`: `status` is
  `setup-status.json` (same folder) (`{v, stage, state: running|done|failed, error: network|storage|
  dependency|other, message, pid, updated}`) or null, `alive` whether its pid still runs, and
  `interrupted` is `state == running` without a live process. The run's output is kept in
  `setup.log` (same folder). Naron's phone installer reads the same file through Termux before a bridge exists.
- Web client state to mirror (localStorage): `naron.sync.v1` = `SyncConfig`, `naron.cloud.v1` =
  `CloudConfig` (Rust: `sync::SyncConfig`, `sync::CloudConfig`, each with `configure_request()`).

## Usage analytics (`usage:analytics`)
Request: `{type:"usage:analytics", reqId}` (no fields). Reply, echoing `reqId`:
`usage:analytics {calls, files, badLines, badFiles, agents?}` (`bridge:error` if the scan throws).
All times are Unix seconds and every bucket the clients draw is UTC (hours, days, weeks starting Monday).
- `calls[]` (one per API response, sorted by `timestamp`): `timestamp` int s, `provider`
  (`claude|agy|gemini|codex`; the app adds `directApi` for its own records), `project` string,
  `sessionId` string, `title` string, `model` string, `inputTokens`, `cacheWrite5mTokens`,
  `cacheWrite1hTokens`, `cacheReadTokens`, `outputTokens`, `thinkingTokens` (ints, fresh input excludes
  cache reads), `webSearches` int, `fast` bool, and **optional `agent`**: int index into `agents`.
- `agents?[]` (**optional**; only agents that have calls): `{id string, sub bool, type string (agent type
  or "main"/"subagent"), description string, category string, categorySource "tag"|"keyword"|"agent type"
  |"main thread"|"main", depth int (0 main, 1+ subagent)}`.
- Absent `agents` / `agent` = an older bridge: clients show Categories and Subagents as unavailable
  (never zeros) and Over time without per-category lines. Unknown fields must be ignored.
- Classification is Acrux's `categorize`: `[tag] ...` or `tag: ...` prefix of the description (valid tag:
  <=24 chars, <=2 words, letters/digits/space/-/_//), else the first word through a keyword table
  (review, research, build, test, fix, read, plan, security), else the agent type (`untagged` for
  ""/general-purpose/fork/claude/self). Main threads: `main thread` (Claude, Antigravity), `main`
  (Gemini, Codex), as on the PC. Sources: Claude `subagents/agent-*.jsonl` + `.meta.json`
  {agentType, description, spawnDepth}; Antigravity `invoke_subagent`/`swarm add` tool calls matched to the
  child conversation ids in the next `GENERIC` line (child usage joins the root conversation's session);
  Gemini `kind:"subagent"`; Codex `session_meta.source.subagent` (+ `thread_spawn.parent_thread_id`).
- Client-side only: Group by / Then by (category, provider, agent type, model, project, chat, agent),
  Over time (hour/day/week) and the subagent CSV (`provider,category,description,model,chat,project,
  tokens,records,duration_seconds,estimated_usd,unpriced_records`, CRLF, quoted, cells starting with
  `= + - @` get a leading `'`).

### Usage budgets (optional field of `usage:refresh`)
`usage:refresh {budgets?: {agy5h, agy7d, claude5h, claude7d}}`: each a token count (int >= 1000) or null/absent
for automatic. The bridge keeps them in memory (the app resends them with every refresh) and uses
`agy5h`/`agy7d` as the denominators of agy's estimated `pct5h`/`pct7d` ahead of its calibrated or default caps
(no 95% soft cap when set). `claude*` are accepted and not used for percentages (Claude reports exact windows
only), as on Acrux where only the Antigravity caps feed the limits scanner. Old bridges ignore the field.

## Images (optional; `bridge/images.mjs`)
A host that supports it lists `"images"` in `bridge:hello.features`. Don't send `image:*` to one without it.
An image in a prompt or a reply is always Markdown, `![alt](path)`, with a path on the host's machine, so
history, the queue and older clients need nothing new.

- `image:read {path, cwd?, mtimeMs?}` -> `image:content {path, mime, mtimeMs, contentBase64}`, or
  `{path, unchanged: true}` when `mtimeMs` still matches, or `{path, error}`.
- `image:upload {name, contentBase64}` -> `image:uploaded {path}` or `{error}`. Stored in `images/uploads`
  of the bridge's state directory; the client then names `path` in the prompt.
- 10 MB per image at most. PNG, JPEG, GIF and WebP, checked by content, not by name.
- `models:list` entries may carry `images: bool`; absent = unknown, treat as able.

## Announcements (optional; `bridge/news.mjs`)

Hosts with `"news"` in `bridge:hello.features` send `bridge:news` after probing the CLIs, on each connection:
`{news: [{id, agent, title, body, action, seen, letter?: {front, back, claim}, url?: string}]}`. `action` is the button's label.
Hosts with `"agyNux"` also list agy's pending TUI NUX cards as `nux:<uid>` (`agent: "agy"`, optional `url` opens in the browser);
clients show each id once (`dismissed_news`). The bridge reads agy's OAuth access token read-only and GETs agy's
`/v1internal/cascadeNuxes` list with agy's user-agent, skipping IDs in agy's `cache/nux_state.json` `dismissed` list.
In a letter a blank line separates paragraphs, `---` is an ornament and `[label](https://…)` a link.
`/ws/tui?cmd=news&news=letter&cwd=…` shows the letter in Claude Code's TUI; other IDs close the socket (1008).
`bridge:recap` (no fields) is answered with `bridge:recap {year, recap, error?}`: the year's Codex totals (`bridge/recap.mjs`),
`recap: null` when there are too few or `error` says why. Counting can take a while on a slow device.

## Issues and pull requests (optional; `bridge/forge.mjs`, Acrux `src/orbit/forge.rs`)

Feature `forge` in the hello. Both hosts run single API requests through the official `gh`/`glab`, which hold the sign-in; no token is ever read or sent. GETs of public repositories work without them.
- `forge:repo { cwd, repo }` → `forge:repo { root, branch, provider: github|gitlab, host, slug, remotes: ["host/slug"], signedIn, cliInstalled }` or `{ error }`. `repo` is what the person typed: a folder, `owner/name`, an address, or empty for the folder's `origin`. `root` is empty when the repository isn't checked out there; `host` when the checkout has no server.
- `forge:call { provider, host, method, path, body?, raw? }` → `forge:call { data }` or `{ error }`. `raw` returns a file's text. Only an allow-list passes: GET of lists, one item with its comments, reviews and diff, and file contents; POST only of a review (GitHub `pulls/N/reviews`, GitLab `merge_requests/N/discussions|notes`). Extend `forgeAllowed` and `allowed` together, with their tests.

## Session flow (optional; `bridge/session-flow.mjs`)
Everything here is optional. A host that supports it lists `"flow"` in `bridge:hello.features` (absent from
older bridges and from Acrux). Clients must not send `flow:*` or `session:seen` to a host without it (an
old bridge would answer `bridge:error`, Acrux ignores them): they show a plain toast instead. Unknown
fields and messages must be ignored. No `P` or `B` change.

- Hello adds `features: string[]`, `flowPaused: bool` (a pause checkpoint waits) and `flowAutoresume: bool`.
- Reply to every `flow:*` request: `flow:result {action: "pause"|"unpause"|..., ok: bool, message: string,
  count?: int, ...}` (carries the request's `reqId`; `message` is a one-line toast text, also on failure).
- Broadcast `flow:state {paused: bool, autoresume: bool}` whenever either changes.

### Pause (`/pause`, `/unpause`, `Alt+Z`)
- `flow:pause {sessionId?}`: for the session on screen (`sessionId`, kept even when idle) and every session
  with a running turn, queued prompts or an open approval: a handoff Markdown is written to
  `~/.gemini/handoffs/<time>-<n>-naron-paused.md` on the host (steps, recent tools and messages, queued
  texts), the checkpoint goes to `session-flow.json` in the bridge state directory, then the turns are
  cancelled, queues dropped and open approvals cancelled. A failed save halts nothing. `ok:false` with
  "Already paused" or "Nothing to pause" otherwise. Acrux's own `/pause` does the same for its panes.
- `flow:resend {sessionId}`: sends the session's *unseen* messages as one prompt (joined by a blank line). Unseen =
  prompts of a turn that ended in an error (or was cut off by a restart) before the agent produced any
  update; the bridge keeps them in `session.flow.undelivered` (saved with the session) until the agent
  produces output, the turn ends otherwise, or the user stops it. `ok:false` "No unseen messages to send"
  or, while a turn runs, "A turn is running...". Reply `flow:result {action:"resend", sessionId, ok, count?, message}`.
- `flow:rollover {sessionId}`: picks one unique name `~/.gemini/handoffs/naron-<16 hex>.md` (as Acrux does),
  runs `/handoff Write the complete handoff to this exact Markdown file: <file>` in the session and waits
  for the turn. Only if the turn ended with `end_turn` (`success`/`stop`), that exact path is a regular,
  non-empty, UTF-8 file of at most 2 MiB (not a symlink), and the session has no queued prompt or open
  approval, does it create a session with the same backend, cwd, model, mode and effort and send it
  `/pickup <file>`. Otherwise nothing is created and the old session is untouched; if only creating the
  session fails, the message says where the handoff was saved. A busy session (turn, queue or approval) is refused up front.
  The reply comes at the end: `flow:result {action:"rollover", sessionId, newSessionId, ok, message}`;
  `ok:false` if the session is busy or the handoff turn failed or was stopped. A client moves to
  `newSessionId` only if it still shows `sessionId`. The new session also arrives in `sessions:list`.
- `flow:options {autoresume: bool}` (no reply; a change is broadcast as `flow:state`): the Autoresume setting, kept
  by the host in `session-flow.json` (default false, as on Acrux). The app sends it on connecting when
  it differs from `bridge:hello.flowAutoresume`, and when the user toggles it.
- `flow:resumed {sessionId, reason}` (broadcast): the bridge is continuing a cut-off turn by sending
  `Continue the interrupted work from where you left off.` as an ordinary prompt (it appears as a user
  message and `acp:prompt_started`). Rules, all on the bridge (`flowResumeDecision`): a turn is
  *interrupted* when the bridge started with it open in `sessions.json` (crash, kill, restart) or when its
  agent process exited during it (an error naming an exit/signal, not a limit or sign-in error). It is
  continued only if Autoresume is on (or `bridge:restart`, `bridge:run_setup`, `bridge:enable_lan` or
  `bridge:update_files` cut it off, which continues whatever the setting says), the agent had produced
  output (otherwise the prompt was never seen: nothing is resent, `/resend` offers it), no approval or
  question was open, it was not itself an automatic resume (one in a row, so it can't loop), the session's
  folder exists, the agent's usage limit (`limitState`) isn't reached and the session isn't in a pause
  checkpoint. The continue prompt runs ahead of the session's queued prompts, which follow. A client
  that merely disconnects changes nothing: the turn keeps running on the bridge.
- Unread (`session.unread`, in every session meta of hello / `sessions:list` / `session:created`): set by
  the bridge when a turn ends (any `stopReason` except `cancelled`) or an approval/question opens, kept in
  `sessions.json`, cleared by `session:seen` or when that session gets a `session:prompt`. Broadcast
  `session:unread {sessionId, unread: bool}` on every change. `session:seen {sessionId}` (client, no
  reply): the client showed the session. Clients keep their own mark from `acp:prompt_finished` and
  `acp:permission_request` (the same triggers as the background notifications, `android-egui/src/notify.rs`)
  and treat the host's `unread:false` as authoritative only when hello listed `flow`.
- `flow:unpause {}`: loads and deletes the checkpoint and sends each still-existing session
  `/pickup <handoff> Resume the paused work, including any interrupted steps, skills, and subagents.`, then
  the prompts that were queued (Acrux drops them). `ok:false` "No saved pause checkpoint found" if none.
