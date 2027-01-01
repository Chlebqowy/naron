---
name: commands
description: Every slash command Naron handles itself (/cd, /new, /mode, /run, !cmd, /edit, /cloud…), what it does, and which ones pass through to the agent; plus modes and effort levels per agent. Use when the user asks about a command or a mode.
---

# Naron slash commands

Typing `/` in the composer opens a slash menu, filtered as you type. The slash icon among the composer pills opens the same menu.
- A menu entry that takes arguments inserts `<cmd> ` into the draft.
- Any other entry runs at once.

Naron handles the commands below itself, so they never reach the agent. Any other `/…` text is sent to the agent as an ordinary prompt. That is how the agent's own commands and skills arrive.

## Handled by Naron

| Command | Effect |
|---|---|
| `!<cmd>`, `/run <cmd>`, `/sh <cmd>` | Runs a shell command on the bridge in the session's folder. Output appears in the chat with "Exit N · Xms". The agent does **not** see it. |
| `/new` | New session for the current agent, in the bridge's default folder |
| `/skills` | Discover project and user skills on the bridge and open the picker. `Ctrl+Shift+S` also opens it. Selecting a skill inserts the agent's native invocation. |
| `/tasks`, `/task [name]` | Opens "Build & test" for the conversation's folder (`/tasks`), or runs a named build, run, test or other command in a shell tab without the agent (`/task test`). Unlike the Shell toolbar's Tasks button (which follows the open terminal), `/tasks` and `/task` stay synced to the conversation's folder. See the `files-editor-shell` skill for `.agents/tasks.json`. |
| `/changes` | Opens the Changes sheet. Switch between the whole conversation and the latest turn to see skills and tools used, files modified, diff counts, and Open/Edit actions. |
| `/letter` | Opens the letter from the Claude Code team as an animation, while Claude Code has one (2.1.352 or newer). "Turn over" shows the back; "Claim your stickers" opens the letter in Claude Code itself |
| `/recap` | Plays your year in Codex as a fullscreen film, counted from the Codex sessions on the bridge's computer. Tap the right side for the next card, the left side to go back |
| `/usage` | Opens the Usage analytics sheet (`F3` on a hardware keyboard) showing token counts, cache hit rate, and estimated API cost across Claude, Antigravity, Gemini CLI, Codex, and Direct API sessions, filterable by provider, project, and UTC date range. Tabs: Summary, Models, Projects, Sessions, Categories (Group by / Then by), Subagents (with Copy subagent CSV) and Over time (Hour / Day / Week, UTC). Categories and Subagents need a current bridge and say so otherwise. Summary also shows the usage budgets from Settings > Agents. |
| `/rename [title]` | Renames the session. With no title, opens the rename field in the top bar. |
| `/cd [path]`, `/workspace [path]` | Changes the session's working folder (the folder must exist). With no path, opens the folder picker. |
| `/pwd` | Shows the current folder |
| `/clear` | Clears the transcript **on screen only**. Nothing is deleted, and the agent keeps its context. |
| `/halt`, `/stop` | Stops the running turn, like the Stop button |
| `/backend <agy\|claude\|codex\|kimi\|local>` | Switches agent. With no argument, cycles to the next one. |
| `/claude [prompt]`, `/codex [prompt]`, `/local [prompt]` | Switches to that agent, and sends the prompt if one is given. There is no `/kimi`; use `/backend kimi`. `/local` works only on a PC bridge or with a Direct API key. |
| `/agy [args]` | Switches to agy. If agy is already active, runs `agy <args>` (with no args, `agy help`). |
| `/models`, `/agents`, `/mcp [sub]`, `/plugins [sub]` | Run `agy models`, `agy agents`, `agy mcp list` or `agy plugins list` |
| `/model <id>` | Sets the model. The model pill is easier. |
| `/mode <id>` | Sets the approval mode (see below). Shortcuts: `/auto`, `/manual`, `/accept-edits`. |
| `/effort <level>` | Sets reasoning effort |
| `/edit <path>`, `/open <path>`, `/editor [path]` | Opens a file in the Editor tab (Vis mode). `/editor` with no path just shows the Editor tab. |
| `/files`, `/shell`, `/terminal`, `/git` | Switches to the Files, Shell, or Git tab |
| `/issues [number]`, `/prs [number]` | Shows the issues or pull requests of the current repository in the Git tab, or one of them |
| `/settings [tab]` | Opens Settings, on the named tab if given (`accounts`, `agents`, `bridges`, `editor`, `keys`, `look`, `conversation-ui`, `sync`, `about`) |
| `/resume` | Opens the Sessions list (same as `Ctrl+S`) |
| `/continue` | Opens the current agent's latest session (in the current folder if it has one there). Runs in the app only. |
| `/continue codex` | Continue with another available agent (agy, claude, codex, kimi or local). Long-press the current agent chip for the same picker. Shares up to 16 recent user and assistant messages (12,000 characters total) in a fresh chat. Keeps the source chat. Wait for pending work and approvals first. |
| `/resend` | `Alt+Enter`. Sends again, as one prompt, the messages you sent that the agent never saw: a turn that failed before the agent produced anything (the bridge or the agent process went away). A toast says so when there are none. Needs a Naron bridge with the flow feature. |
| `/rollover` | The session writes a handoff to one exact new file in `~/.gemini/handoffs/` (`/handoff …`); only if that turn finished normally and the file is there and readable, a fresh session with the same agent, folder, model, mode and effort starts, and picks that exact file up (`/pickup <file>`); Naron moves you to it. Otherwise it stops with a message and changes nothing. It runs on the bridge, so it finishes even if the app is closed. Refused while a turn runs, messages are queued or an approval is open. Needs the flow feature. |
| `/pause`, `/unpause` | `/pause` stops the work of every session that has any (running turns, queued messages, open approvals) plus the one on screen, and saves a handoff for each in `~/.gemini/handoffs/` on the bridge's machine. `/unpause` sends each of them `/pickup <handoff> Resume the paused work…` and puts its queued messages back. `Alt+Z` toggles. Needs a Naron bridge with the flow feature: an older bridge or Acrux shows a toast and does nothing. |
| `/cloud [sync\|save\|list\|init\|status]` | Cloud conversations. With no argument, runs `sync`. `list` opens the drawer. |
| `/cloud next` | Switches to the next cloud location (`Alt+L`) |
| `/cloud repo [url [branch]]` | Shows the active location's repository, or sets its URL (and branch) |
| `/cloud open <id or title>` | Opens a saved cloud conversation from the list |
| `/image [path]` | Attaches an image to the message. With a path, one on the bridge's machine; with none, opens Android's photo picker. Shows a toast if the agent or model can't see images. |
| `/dictate`, `/voice` | Opens the microphone to speak a message (`Alt+V`). Android only. |
| `/tts [on\|off]` | Reads replies aloud, or stops doing so (`Alt+R`); the same as the loudspeaker in the message box. Android only. |
| `/drive` | Starts or ends drive mode, a hands-free conversation (see the chat guide). Android only. |
| `/speak` | Reads the last reply aloud once, even when replies are otherwise silent |
| `/speech` | Chooses the speech language, and whether the linked computer or the phone recognises and speaks. Android only. |
| `/copy` | Copies the last reply |
| `/allow`, `/always`, `/deny` | Answer the pending tool approval like the card's buttons (`Alt+Y`, `Alt+A`, `Alt+N`). A toast says so when none is pending. |
| `/top`, `/bottom` | Scroll the conversation to the start or the latest message (`Alt+PageUp`, `Alt+PageDown`) |
| `/hex [path]` | Opens a file in the Editor's Hex mode. With no path, switches the open file to Hex. |
| `/login` | Opens Settings → Accounts and starts sign-in for the current agent |
| `/theme [name]` | Sets a stock theme by id or name (`dark`, `black-hole`, `light`, `light-color`, `slate`, `laptop`) or a saved custom theme by name. With no name, cycles through stock and custom themes. An unknown name shows a toast and changes nothing. |
| `/reconnect` | Restarts the bridge if connected. Otherwise starts the Termux bridge or reconnects. |
| `/update-bridge`, `/termux-setup` | Reruns `termux-setup.sh` on the bridge and restarts it. Needs a connection. |
| `/sync [pull\|push\|status]` | Runs that config-sync action (the Sync tab's Pull & Apply, Commit & Push, Status) and opens Settings → Sync to show the log. Needs a connection. With no argument, just opens Settings → Sync. |
| `/rc [link]` | With an `https://claude.ai/code…` link, joins that Claude Remote Control session. With an `orbit://pair?…` link (or `<url> <token>`), starts pairing in Settings → Bridges, where the code must be confirmed on both devices. With no argument, opens the Claude Remote Control box in Settings → Bridges. |

## Listed in the menu but passed to the agent

`/plan`, `/goal`, `/compact`, `/boost`, `/grill-me`, `/teamwork`, `/swarm`, `/browser`, `/schedule`, `/learn`, `/handoff`, `/pickup`

Naron only shows these as shortcuts. Each agent interprets them its own way, as one of its own commands or skills, or as plain text.

Agent-native commands with a TUI of their own, such as `/config` or `/permissions`, work best in the agent's TUI. To open it, go to the Shell tab and tap "Shell" → "<Agent> TUI".

## Approval modes

Set a mode with the "Mode: …" pill (tap to choose) or with `/mode`.

| Agent | Modes |
|---|---|
| agy, Claude | `auto` (approve everything), `manual` (ask for each tool call with an approval card), `accept-edits` (file edits allowed, others asked), `plan` (plan only, no changes) |
| Kimi | `auto` (runs unattended, sensitive operations included), `manual` (asks before edits and commands), `yolo` (Kimi approves routine operations itself and still asks about sensitive ones), `plan` |
| Codex | `suggest` (read-only sandbox), `approval-only` (trusted reads, ask for edits and untrusted commands), `auto-edit` (may write in the workspace), `full-auto` (no sandbox, web search on) |
| Local | `code` (the PC's `coder` agent: it plans, reads, edits and runs, asking before each write or command, then reviews its work), `chat` (Ollama) |

The first switch to `auto` asks for a one-time confirmation: "Enable Auto mode (bypass approvals)?".

## Effort

Set effort with the "Effort: …" pill (tap to choose) or with `/effort`.

| Agent | Levels |
|---|---|
| agy, Claude | low, medium, high, xhigh, max |
| Kimi | low, high, max |
| Codex | GPT-6.3 Astra supports low, medium, high, xhigh, max, ultra and persistent. Other models vary. |
| Local | none |

- The live model list can narrow these levels, or add some: Codex's list comes from the CLI (`codex debug models`) with each model's own levels, up to `ultra` and `persistent`.
- The pill is hidden when the model has no effort levels.
- For Claude, a change restarts the agent process, and the session carries on.

## Keyboard (hardware)

| Shortcut | Opens |
|---|---|
| `Ctrl+M` | Model picker |
| `Ctrl+Shift+S` | Skill picker |
| `Ctrl+O` | Mode |
| `Ctrl+E` | Effort |
| `Alt+1`…`Alt+4`, `Alt+9` | Switch agent (agy, Claude, Codex, Local, Kimi) |
| `Alt+V` | Dictate a message; again to stop and keep the text |
| `Alt+R` | Read replies aloud, or stop |
| `Alt+Z` | Pause all work, or resume it when paused |
| `Alt+Shift+I`, `Alt+Shift+U` | Issues, pull requests |
| `Alt+Enter` | Resend the messages the agent hasn't seen |

The `settings` skill (Keys tab) has the full list.
