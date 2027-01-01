---
name: settings
description: Naron's Settings sheet tab by tab (Accounts, Agents, Bridges, Editor, Keys, Look, Conversation UI, Sync, About). Use when asked where a setting is or how to change sign-in, defaults, themes, sync or keys.
---

# Naron Settings

Settings is a bottom sheet titled "Settings" with a **"Search settings"** field (press `/` or `Ctrl+F` on a hardware keyboard, or tap to search and jump to any tab) and an X ("Close settings") at the top. Ways to open it:
- The drawer's settings entry opens **Accounts**. The drawer's link and cloud-setup entries open **Bridges** and **Sync**.
- With a hardware keyboard, `Ctrl+,` opens it, and pressing it again closes it.
- The editor's settings action opens **Editor**.
- Connection problems offer buttons that open **Accounts**, **Bridges** or **Keys**.

The tab strip scrolls sideways. In order: **Accounts, Agents, Bridges, Editor, Keys, Look, Conversation UI, Sync, About**.

How changes are saved:
- **Agents, Bridges, Editor, Keys and Sync** keep drafts. Tap "Save settings" to apply them and close the sheet, or "Cancel" to drop them. If a Bridge URL or shortcut override is invalid, Save jumps to that tab and shows the error.
- **Look** and **Conversation UI** apply changes immediately.
- **Accounts and About** have no Save button.

## Accounts

**"Agent accounts (Sign in)"** has one row each for "Antigravity (agy)", "Claude Code", "OpenAI Codex" and "Kimi Code". Each row shows:
- the sign-in status: "Signed in", "Not signed in" or "Signing in…"
- whether the agent is installed: "Installed · v…" or "Not installed"
- the account's model

Each row has two buttons, which need a bridge connection:
- **"Install" / "Update"**. If consent is needed, a centered Terms of Service and AI notice opens. On short screens, scroll inside the notice to reach "I agree…" and "Agree & continue". Install progress appears in a log box.
- **"Sign in" / "Re-auth"**. For Kimi, this switches to Kimi and opens the Shell tab with Kimi's own TUI so the user can sign in there.
- When a newer version of Claude Code, Codex or Kimi Code is out, a card "<Agent> <version> is out" shows above that agent's empty chat with "Open Accounts" (here) and "Not now". "Not now" hides it until the next version. The bridge learns the newest version from the public npm registry at most every six hours and sends nothing about the user; `NARON_NO_UPDATE_CHECK=1` on the bridge turns the check off.

On Termux, if Codex reports an unsupported sandbox or “Permission denied (os error 13)” during the sandbox check, Naron tests its own helper with the selected restrictions. If startup still fails, use `/update-bridge`, then **Update** for Codex to rebuild the helper. Include both the Codex probe and Naron helper messages in a bug report. Older kernels without seccomp notification file-descriptor support require a Linux bridge for those modes.

While a sign-in runs, a sign-in box appears with:
- "Copy code" (a device code)
- "Open sign-in page" and "Copy link"
- a toggle between "Use a code instead" and "Auto sign-in link"
- a "Paste auth code (if prompted)…" field with "Send" and "Stop"
- for Claude only: "Use default theme", "Use Claude subscription" and "Retry Claude sign-in"

A bridge on this phone prefers the auto link. A PC bridge prefers the manual link.

**"Direct APIs (no CLI or bridge)"** lets Naron talk to an API without an agent CLI.
- Providers: "Gemini", "Anthropic", "OpenAI", "Kimi" and "Custom" (any OpenAI-compatible API). "●" marks enabled providers.
- Fields: "API key", "Model ID", and "Base URL" (required for Custom).
- Buttons: "Enable direct API" (later "Save API settings"), "Test & fetch models", "Disable" and "Terms". A successful test adds the models to the chat model picker.
- Keys stay on the device and never go to a bridge.
- Remote URLs must use https. http works only for localhost.

## Agents
**Car** is always visible at the top of Agents. **Enable car mode** switches hands-free mode on or off immediately. Cancel does not undo this switch.

Car defaults apply to new drive conversations only. Select the car agent, model and effort here, or save the current combination from the provider menu in Android Auto. Changing defaults starts a fresh car chat next drive. The phone’s coding defaults stay separate.

**Prompt overlay** controls app runtime instructions and extra first-turn text. Save settings and start a new chat. Reset overlay restores runtime instructions and clears custom text. Conversation titles have separate controls. Direct API chats only use the title and custom text.

- **"New sessions"**: choose the **Default agent**, toggle **"Remember the last agent mode"** across restarts, pick a **Default effort** (`low`–`max`), and optionally set a per-model effort override for the active model.
- **"Conversation titles"**: toggle **"Generate conversation titles"** (on by default) so the model generates a short title on the first reply of an unnamed chat, and edit **"Title prompt"** (with **"Reset default"**) to customise how titles are written.
- **"Default modes"**: pick `"Use usual mode"` or an explicit startup mode for each agent (`agy`, `Claude`, `Codex`, `Kimi`, `Local`).
- **"Default models"**: set a default model ID per agent (or tap one of the quick picks; leave blank for the agent's own default).
- **"Local LLM"**: optional Ollama server address for PC local sessions.
- **"Usage budgets"**: four token budgets as on Acrux (Antigravity 5 hours and 7 days, Claude 5 hours and 7 days; `25M`, `500k` or a plain number, empty = automatic). The Antigravity budgets become the divisor of its estimated meter and notice; all four show against use in /usage > Summary, with a warning from 90%.

## Bridges

This tab controls where agents run and how devices link up. See the `connections` skill for step-by-step flows.

- **"Where agents run"**: "This phone (Termux)" (default) or "A PC bridge". "Guided setup" opens the first-launch pages again (computer, this phone or an API key). The computer page has its own scanner and paste field.
- **Peer pills**: Phone, PC and any saved peers. "+ PC" and "+ Phone" add more.
- **"Link type"**:
  - "Naron bridge" shows "Quick pair": paste an `orbit://pair?...` link and tap "Apply". Both devices then show a code to confirm.
  - "Claude Remote Control" takes a `https://claude.ai/code/…` link and has a "Join session" button.
- **Per-peer fields**:
  - "Peer name"
  - "Bridge URL" (phone default `http://127.0.0.1:8787`)
  - auth token (hidden once paired)
  - "Default workspace path"
  - "Hide this address in the sidebar"
  - "Remove peer"
- **Termux box** (phone peer on Android): "Restart bridge", "Set up Termux", "Open Termux", "Termux battery settings" and "Developer options".
- **Connection box**:
  - For the peer in use, it shows "In use · Connected / Starting Termux… / Connecting… / Offline", host and version, and a "Reconnect" button.
  - For any other peer, it shows "Not in use" with a "Use <peer>" button.
- **Sharing**:
  - "Share this device (LAN active / Localhost only)", with a QR code in LAN mode.
  - "Copy pairing link", "Copy token" and "Enable LAN hosting (auto-generate token)".
  - "Forget phones" revokes every paired phone.
  - An incoming request shows "A device wants to pair. Code: …" with "Codes match" and "Reject".
- **"Claude Remote Control on PC (claude rc)"** appears when the bridge has it: "Start claude rc", "Stop claude rc", "Join session" and "Copy URL", plus a log.

## Editor

- **"Terminal editor"** picks the program used by the Editor's Term mode and by Edit on file cards: "Auto", "micro", "nano", "nvim" or "vim".
- A custom command can also be typed. "auto" follows Termux's `$VISUAL` / `$EDITOR`.

## Keys

Shows whether a physical keyboard is connected and lets you remap Naron's hardware-keyboard shortcuts (Navigation & modes, Appearance & layout, Chat & agents, Settings). Enter a chord such as `Ctrl+Shift+K` or `F8` in any field, clear a field to restore its default, or tap **"Reset shortcuts"** to restore every binding. Invalid keys, reserved keys (like `Escape` or bare letters), and conflicting bindings in overlapping scopes are rejected on Save. Editor shortcuts follow the host's `~/.config/micro/bindings.json`.

Default highlights:

| Shortcut | Action |
|---|---|
| `Ctrl+Shift+Space` | Composer |
| `Ctrl+Shift+M` | Conversation |
| `Ctrl+B` / `Ctrl+Shift+B` | Sessions drawer |
| `Ctrl+Shift+F` / `E` / `J` | Files / Editor / Terminal (Shell) |
| `Alt+Shift+C` / `R` / `T` | Build / run / test the project |
| `Ctrl+,` | Settings |
| `Ctrl+Shift+O` | Workspace picker |
| `Ctrl+S` / `Ctrl+F` / `Ctrl+Q` | Save, find in, or close the editor file (`micro`) |
| `Ctrl+Z` / `Ctrl+Y` | Undo / redo (`micro`) |
| `Ctrl+M` / `Ctrl+O` / `Ctrl+E` | Model / mode / effort picker |
| `Ctrl+Shift+P` / `Ctrl+Shift+S` | Slash commands / skills picker |
| `Alt+1` / `Alt+2` / `Alt+3` / `Alt+4` / `Alt+9` | Switch to agy / Claude / Codex / Local (PC bridge only) / Kimi, as in Acrux. A remap saved under `Alt+4` now belongs to Local; Kimi's default is `Alt+9`. |
| `Page Up` / `Page Down` | Scroll the conversation |
| `[` / `]` (Conversation mode) | Jump to the previous / next message with a tool call |
| `T` (Conversation mode) | Show or hide only the thinking of the highlighted message (`Ctrl+R` does the latest thinking) |

## Look

**"Appearance & Typography"**
- **"Color theme"**: stock themes "Naron (Dark)" (default), "Black Hole", "Starlight (Light)", "Aurora Light", "Slate (Dark Gray)" and "Laptop" (warm parchment). Editing any look setting while a stock theme is active creates and switches to a separate custom theme, leaving the stock theme untouched.
- **"Your themes"**: lists saved custom themes and "New theme" (adds a new custom theme with Background, Surface, Accent and Text hex fields plus per-agent colour schemes). Select a custom theme to switch to it; with a custom theme selected, edit the name field and tap "Rename theme" to rename it. Theme names and internal IDs never overwrite another theme.
- **"Colours follow the active agent"** (on by default) tints the UI by the selected agent.
- **"Quick accent override"**: "Theme", "Gold", "Cyan", "Ember", "Violet", "Emerald", "Rust" or "Cobalt" — picks one accent ramp across the whole app without editing custom hex colours.
- **"App icon"**: Claude, agy, Codex, Kimi or Local, and in Naron Testing also Testing, its default. This changes the Android launcher icon. Changing it restarts Naron. Save the open file, wait for the save to finish and send or clear any message draft first.
- **"Font"**: "Naron" (Inter + Space Grotesk + JetBrains Mono), "Geometric" (Space Grotesk + JetBrains Mono), "Mono" (JetBrains Mono everywhere) or "System".
- **"Effects"**: "Full" (default), "Fast" (still decoration, no blur) or "None" (flat solid colours with no gradients, blur or decorative motion).
- **"Snow"**: falling snow overlay (off by default). Naron offers it on first open in the Christmas-decorations season (1 December – 6 January) and offers to turn it off after 6 January if it is still on.

**"Shapes, surfaces & backdrop"**
- **"Corners"**: "Theme" follows the selected theme; "Sharp", "Crisp (4 px)", "Rounded" and "Soft" override surface and control radii.
- **"Surface finish"**: "Theme", "Glass", "Solid" or "Framed" (crisp framed trim and offset shadow).
- **"Borders"**: "Theme", "1 px", "2 px" or "3 px".
- **"Backdrop"**: "Theme", "Vivid", "Subtle", "Mesh only" or "Flat".
- **"Interface scale"**: "90%", "100%", "110%" or "120%".
- **"Reset shape & backdrop overrides"** restores all of the above to their theme defaults.

**"Speech bubble"**
- Shows a live preview of your user message bubble.
- **"Bubble shape"**: "Theme", "Chat", "Pill", "Card", "Sharp" or "Minimal".
- **"Bubble style"**: "Theme", "Gradient", "Agent", "Soft glass", "Outlined" or "Solid".
- **"Alignment"**: "Right", "Left" or "Full width".
- **"Bubble colour"**: quick swatches ("Theme", "Indigo", "Slate", "Rust", "Amber", "Cobalt", "Emerald", "Plum") or a custom `#rrggbb` hex override (text contrast adjusts automatically).
- **"Reset speech bubble"** restores bubble defaults.

**"Termux appearance (optional)"** shows for a Termux bridge.
- "Install & apply rice" installs Starship, ble.sh and shell tools, and matches the colours to the theme.
- "Restore backup" goes back to "Original configuration" or to the state "Before last reapply".

## Conversation UI

- **"Skills & tools used"** starts collapsed or expanded.
- **"Sub-agents"** offers "Active only", "Active or idle" (default), and "Always collapsed". A sub-agent is idle while queued or waiting. Tap the sub-agent pill in chat to show all sub-agents.
- **"File list"** offers "Collapsed, changed only" (default), "Collapsed", "Changed only", and "Expanded". Both collapsed options hide the rows initially. When opened, "Collapsed, changed only" filters to changed files, and "Collapsed" shows all touched files.
- **"Interrupted turns"**: **"Autoresume interrupted conversations"** (off by default, as on Acrux). When enabled, if a desktop bridge restarts or an agent process exits in the middle of a turn, the bridge continues that turn once by sending "Continue the interrupted work from where you left off." It happens on the bridge, so it works with the app closed. It never resends a prompt the agent already had (a prompt the agent never saw stays for `/resend`), never continues a turn that was waiting for an approval or an answer, never one resumed already, and not while the agent's usage limit is reached or work is paused. Termux bridge restarts (including crashes) and restarts requested from Naron (`/reconnect`, update, LAN) use the same one-time continuation and safety checks even with this setting off. Your phone merely disconnecting never triggers it: the bridge keeps working. Needs a Naron bridge with the flow feature; the app sends the setting on connecting.
- **"Notifications"**: toggle **"Background notifications"** (on by default) to receive native Android notifications when an agent finishes a turn, asks a question, or requests tool approval while Naron is backgrounded (`POST_NOTIFICATIONS`, with **"Allow notifications"** and **"Notification settings"** buttons on Android). Notifications clear when you return to Naron. They can be answered in place, or by voice in a car.

## Sync

**"Global cloud conversations"** syncs chats through private Git repositories.
- Turn on "Enable cloud conversation sync" first.
- Then add one or more locations with "+ Location". Each location has:
  - name, branch and "Private Git repository URL"
  - an optional local folder
  - "Location enabled"
  - "Auto-save & sync in background" (on startup, after turns, every 5 minutes)
- Buttons: "Sync now", "Initialize repo", "Status" and "Remove".

**"Config sync"** keeps agent setup folders (`~/.claude`, `~/.gemini`, `~/.codex`…) in one Git repo.
- "Sync agent setup directories with Git" turns it on, and "Git repository URL" sets the repo.
- "Base config agent": the other enabled agents are forks of it, and each gets its own instruction file name.
- Each agent row has a checkbox, its folder, a role ("Base", "Fork" or "Skipped") and a branch.
- "Auto-sync enabled configs in background" (startup and every 5 minutes).
- Buttons: "Pull & Apply", "Commit & Push" and "Status".
- "Sync base branch" has "Merge into base", "Sync to branch" and "Two-way sync". They need another branch name, such as `main-laptop`.

**"Naron config in Git"** uploads or downloads Naron's own portable settings (`naron-settings.json`: theme, custom palette, look overrides, fonts, agent defaults, keyboard shortcuts, and sync/cloud repo coordinates) on a dedicated branch (default `naron-config`; `main`/`master` are rejected).
- Leave **"Config repository"** blank to reuse the Config sync repository or `~/.claude`'s Git origin.
- **"Upload"** commits and pushes portable settings; **"Download & apply"** pulls and applies them immediately.
- Bridge tokens, Direct API keys, local folder overrides, and machine-local bridge targets are never uploaded and stay intact on download.

## About

- **"Naron Testing"** appears first, in Naron Testing only: a separate app that installs next to Naron with its own settings, Termux folders and ports. It can still break things, because Termux packages, the agent CLIs with their sign-ins and the terminal look are shared with Naron.
- **"Report an issue"** comes next, for bug reports and feature requests alike, with "Report on GitHub", "View issues" and "Email". See [Reporting Naron issues](#reporting-naron-issues).
- **"Acrux on desktop"** links to the desktop app when its site is reachable.
- **"Diagnostics"**:
  - "Record terminal sessions to a separate log" (off by default).
  - Log viewers "Event log", "Terminal log" and "Crash log", with "Copy". Ask the user for these when debugging Naron.
- **"SYSTEM & VERSIONS"** has a "Refresh" button. It lists:
  - Naron app and Bridge versions (or "Offline")
  - "Termux setup" or "Host runtime"
  - "Micro editor"
  - "Renderer" FPS
  - every agent CLI's version

## Not in Settings

- **Bridge updates** are automatic. When the app's bundled bridge differs from the one installed, Naron pushes it to Termux and restarts it. To force an update, use `/update-bridge` or "Set up Termux".
- **Usage and limits** are in the composer (see the `chat` skill).

## Reporting Naron issues

Settings → About → Report an issue is for bug reports and feature requests; both are welcome. It opens GitHub by default. View issues lists existing reports. Email opens a prefilled bug or feature request draft to `subpage_commute_0t@icloud.com`.
When asked to file a report, check for duplicates, draft a title and body with reproduction steps, expected and actual results, and known app version and platform (for a feature request: the desired behaviour and why it helps). Omit private paths, credentials, transcripts and logs. Show the exact public report and destination for approval. Only after approval, use authenticated `gh issue create --repo Chlebqowy/naron --title ... --body-file -` with the reviewed body on stdin. Return the resulting URL. If unavailable, provide the draft and https://github.com/Chlebqowy/naron/issues/new for manual submission. Never retry an uncertain submission without checking for duplicates.
