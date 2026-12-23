---
name: overview
description: What Naron is, how its screens fit together, the environment agents run in under Naron, and which other Naron skill covers what. Read first when the user asks anything about the Naron app itself.
---

# Naron overview

Naron (`naron`) is a mobile-first Android app, with a desktop build, for driving AI coding agents:
- Google Antigravity (`agy`)
- Claude Code (`claude`)
- OpenAI Codex (`codex`)
- Kimi Code (`kimi`)
- local models (on a PC)

The agents run on a **bridge** in Termux on the phone or on a PC. Naron shows their conversations natively.

## Screens at a glance

- **Top bar**: menu (drawer), session title, connection chip, agent chip, and the tabs **Chat · Files · Editor · Shell · Git**.
- **Drawer**: bridges, agents, sessions, cloud conversations, theme, Apps, Settings.
- **Apps** (Android): search and launch the phone's apps, from the drawer or `/apps`. Naron can also be the phone's home app.
- **Chat**: the workspace bar (current folder), messages, approval cards, and the composer with mode, effort, model, slash and usage pills.
- **Files**: browse the bridge's folders. Open, edit, link to chat, or trash files.
- **Editor**: Vis (text), View (Markdown preview), Diff (vertically tiled diff viewer), Hex, and Term (micro, nano, vim…).
- **Shell**: persistent shells, plus each agent's own TUI.
- **Git**: commit and branch graph, changed files per commit, checkout, copy hash, and Diff viewer integration.
- **Settings**: Accounts, Agents, Bridges, Editor, Keys, Look, Conversation UI, Sync, About.

## Which skill to read

| Topic | Skill |
|---|---|
| Slash commands, approval modes, effort levels | `commands` |
| Top bar, drawer, messages, approvals, composer, queueing, usage | `chat` |
| Files, Editor, Shell and Git tabs, `naron-edit` | `files-editor-shell` |
| Every Settings tab and control, Naron as the home app | `settings` |
| Termux and PC bridges, pairing, Remote Control, Direct API, cloud and config sync, updates, troubleshooting | `connections` |

## What this means for you, the agent

- **The user is probably on a phone.** Keep replies short and well structured. Markdown, tables and code blocks render natively. Wide tables and long lines are hard to read.
- **Files you touch become tappable cards under your message.** This covers files you read, write or edit, and files your shell commands change inside the workspace. Mention files with a `file://` URL or full path so the user can open them.
- **Naron handles some commands itself, so you never see them.** `/cd`, `/new`, `/mode`, `!cmd` and the rest are in the `commands` skill. If the user asks how to do one of those things, tell them the command or the UI control; don't try to do it yourself.
- **In `manual` mode, your tool calls wait for the user.** An approval card asks the user to allow each one, and questions you ask through a question tool appear as cards.
- **The user can queue follow-up messages while you work.** Claude receives them inside the running turn.
- **On Termux:**
  - Commands run with `$PREFIX/bin/bash`, and `USE_BUILTIN_RIPGREP=0` (Termux's `rg`).
  - There is no root, `/usr` or `/tmp`; use `$TMPDIR`.
  - To show the user a file, suggest `naron-edit <file>`.
- **To point the user at something in the app, name the exact on-screen labels in quotes**, e.g. Settings → Bridges → "Set up Termux".
- **These skills are written for the Naron version stamped at the top.** If what the user sees differs, trust the screen and say so.
