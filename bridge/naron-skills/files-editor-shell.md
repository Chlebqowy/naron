---
name: files-editor-shell
description: Naron's Files, Editor (Vis/View/Diff/Hex/Term) and Shell tabs, their buttons, limits and keyboard shortcuts, plus naron-edit. Use when the user asks how to browse, open, edit or link files, or how to use the shell or an agent's TUI.
---

# Files, Editor and Shell tabs

The main tab bar is "Chat", "Files", "Editor", "Shell", "Git". On narrow screens only the icons show.

All three of these tabs share one toolbar style:
- **Portrait:** buttons wrap onto several lines.
- **Landscape or a short window:** buttons sit on one row that scrolls sideways.

## Files

Filename colors in Files, Editor, chat attachments and changes follow the host’s `EZA_COLORS`, then its eza theme (`theme.yml`/`theme.yaml` in `$EZA_CONFIG_DIR`, `$XDG_CONFIG_HOME/eza`, or `~/.config/eza`), then `LS_COLORS`. Reopen a folder to refresh the host’s theme.

Files browses the folders of the **bridge** machine (Termux or the PC), not the phone's shared storage. To reach shared storage, go to `~/storage/shared` after `termux-setup-storage`.

**Toolbar:**
- "Home" goes to the bridge's home folder. "Up" goes to the parent folder.
- "Shell" opens a shell in the folder on show.
- "File" and "Folder" open an inline field to create one. "Create" or Enter confirms it.
  - A new file opens in the editor.
  - A new folder is entered.
- Up to 3 chips for recently opened files.
- A path bar ("~/projects") with "Go".

**Listing:**
- Folders come first, then files. Dotfiles are sorted last.
- `.git` and `node_modules` are never listed.
- At most 120 folders and 300 files are shown.
- There is no hidden-files toggle.
- Names are coloured by the host's eza theme / `EZA_COLORS` / `LS_COLORS` (by type and extension), falling back to Naron's Termux appearance colours when no eza theme is configured.

**Folder rows** have one button, "Open a shell in <folder>": a new shell tab there. On a host with a single shell that is already running, the `cd` command is typed for the user to send.

**Tapping a file name:**
- Markdown (`.md`, `.markdown`, `.mdx`, `.mkd`) opens Editor in **View** (preview).
- Files with syntax-highlight support open in **Vis**.
- A Linux program or script without syntax highlighting is typed into the Shell tab as a command, for the user to send.
- Anything else opens in the phone's default app.

**Row buttons** (icon only; the tooltip says which is which):
- **Open:** opens the file in the device's default app.
- **Run** (in place of Open, on Linux programs and scripts): starts it in a shell tab of its own. Needs a current bridge; not on Windows PCs.
- **Link:** adds `File: "<path>"` to the chat draft and switches to Chat. This is how users point the agent at a file.
- **Edit:** opens the Vis editor, even for Markdown.
- **Trash:**
  - The first tap arms it (a red check), and the second moves the file to `~/.naron-trash`.
  - Files only, not folders.
  - It is refused while that file is open in Editor.

**Hardware keys:**
- arrows or `j`/`k` move
- Enter or `l` opens; Backspace or `h` goes up
- `e` edit, `o` open, `x` run, `c` link to chat
- Delete trashes (press twice)
- `n` new file, `m` new folder, `r` refresh, `t` shell in this folder, `T` shell in the highlighted folder

## Editor

With nothing open it shows "No file open". Files can be opened from:
- Files
- tapping a file in a chat message
- the recent chips
- `naron-edit`
- `/edit <path>`
- another Android app such as Files ("Edit in Naron" / Share) for code and text files (`.rs`, `.py`, C/C++, Markdown, JSON, etc.); these open and save directly on the device without needing a bridge (Vis/View/Hex modes; read-only if the source app didn't grant write access)

**Modes** (segmented control `Vis | View | Diff | Hex | Term`; View shows only for Markdown):
- **Vis:** the text editor.
  - Line numbers, find, undo/redo (100 steps), Indent/Dedent, Dup (duplicate line), Wrap, "> Cmd" and "$ Shell".
  - The gutter marks changes against git's last commit (without git, against the saved file): added, modified, and a short tick where lines were deleted.
  - A new line keeps the previous line's indentation.
  - Syntax highlighting is always on while editing (first 4000 lines). Wrap is on by default; turning it off scrolls long lines sideways.
  - Pinch to zoom (8–24 pt).
- **View:** rendered Markdown. Text can be selected and copied.
  - Vis, View and Diff switch live and keep the draft.
- **Diff:** vertically tiled two-pane diff viewer (old on top, new on bottom) with synced scrolling, syntax colours, word-level change highlights and foldable unchanged runs (tap a folded bar to expand).
  - Compares the live draft against git `HEAD` (when tracked) or the last saved file, with toolbar buttons to switch between **HEAD**, **Disk**, or **Compare…** (choose both sides), plus **↑ Hunk** / **↓ Hunk** and **Expand** / **Fold**.
  - In **Compare…**, select Old or New, then tap a file chip or type a path relative to the open file. Each side can have its own Git revision (commit, tag, branch or `HEAD~1`). A path alone reads disk. A revision alone reads the open file at that revision. Leave both fields on one side blank to use the unsaved draft. Tap Compare to load both snapshots. Pinch to zoom.
- **Hex:** a byte editor with hex and ASCII columns (16 bytes per row, or 8 or 4 when the screen is too narrow).
  - Tap a cell to edit it.
  - "+00" appends a byte, "Del" deletes one.
  - A command input works with five buttons (Enter repeats the last one):
    - "Go": offset `255`, `0x1F`, `+16` or `-16`.
    - "Find": `DE AD` (also `0xDE,0xAD`) or `"text"`; wraps to the start.
    - "Ins": inserts such bytes or text before the selected byte.
    - "Fill": `byte [count]`, e.g. `FF 16`, overwrites from the selected byte, growing the file at its end.
    - "Cut": truncates to the given length (a longer one pads with zeros); empty cuts from the selected byte on.
  - It has its own undo.
- **Term:** opens the file in a terminal editor, chosen in Settings → Editor. Auto follows `$VISUAL`/`$EDITOR`, otherwise micro, nano, nvim or vim.
  - Extra keys: Save, Quit, Undo, Redo, Find, Esc, arrows.
  - Text typed in the input bar goes to the editor. "Kbd" types directly.
  - Tapping the editor badge opens Settings → Editor.

**Toolbar:** Mode switch, filename (● when unsaved), Find, "> Cmd", "$ Shell", "Keys" (lists the commands and hardware keys), "Link L…", Undo/Redo, the text tools, "Reload", and "Save" (shows "Saving…", then "Saved").

**Linking lines to the agent ("Link L12" / "Link L12–18", Vis only):** adds `File: "<path>" (lines 12-18)` to the chat draft and switches to Chat. Select text first to link several lines; without a selection it links the caret's line. When you get such a reference, read those lines of the file. It is refused while the file has unsaved changes, because the line numbers would not match the file on disk.

**Command bar ("> Cmd"):** micro's commands. Tap a suggestion or type, then "Run" (or the keyboard's Done). ↑ recalls earlier lines.
- `save [path]`, `quit`, `wq`, `discard`, `open [path]` (relative to the file's folder), `diff [head|saved|path]`, `reload`, `undo`, `redo`, `hex`/`text`, `help`.
- Text saves preserve LF or CRLF. Mixed files keep terminators by row, using the first row’s convention for extra lines.
- Save As changes the path only after the bridge confirms the write. `wq` keeps the file open if you edit during a save. Close, Back and Reload preserve unsaved edits. Use `discard` to restore the last saved content.
- `goto <line>[:col]`, `find <text>`, `findnext`, `findprevious`, `replace <old> <new>` (every occurrence; replace has no button or key of its own).
- `link [first[-last]]` links lines to the chat draft (the selected ones without a range).
- Line actions: `togglecomment`, `cutline`, `deleteline`, `duplicateline`, `movelinesup`, `movelinesdown`, `jumptomatchingbrace`.
- `set <option> <value>` for `tabsize`, `tabstospaces`, `autoindent`, `softwrap`, `diffgutter`; `toggle softwrap`.
- `run <command>` or `term` (opens the shell bar). micro action names such as `togglecomment` also work. Comment toggling preserves indentation and trailing spaces and leaves incomplete block delimiters alone.
- In Hex mode: `goto`, `find`, `insert`, `fill <byte> [count]`, `delete [count]`, `truncate`. Use a positive fill count. Invalid counts leave the file unchanged.
- There are no splits or multiple cursors.

**Shell bar ("$ Shell"):** runs one command in the file's folder and shows its output (60 s limit, no interactive programs). Use the Shell tab for interactive programs. If submission fails, reconnect and retry.

**micro config:** the bridge machine's `~/.config/micro/settings.json` (`tabsize`, `tabstospaces`, `autoindent`, `softwrap`, `diffgutter`, `ft:` overrides) and `bindings.json` apply. Without them: tabs of width 4, auto-indent and the diff gutter. Saving either file in the editor applies it at once.

**Find bar:**
- "Find or :line". Type text, or a number (or `:N`) to jump to that line.
- ↑ and ↓ (or Enter) step through matches. Opening Find focuses the query field. Changing the query selects the first match. Closing Find leaves the position available to the next and previous shortcuts.

**Footer:** file type, "Ln a/b", bracket match for the last bracket on the active line, Wrap, and the save state ("Saved" / "● Modified") with the path.

**Limits and errors:**
- Files over 2 MB can't be opened in Vis or Hex.
- A file with NUL bytes or that isn't UTF-8 shows "Cannot open in this mode", with "Retry", "Open in hex editor" and "Open in terminal editor".
- Load or save errors show "Could not load/save file". If the bridge is offline, the message is "Connect to a bridge to load this file."

**Unsaved changes:**
- Naron won't open another file, or switch to or from Hex or Term, until the current one is saved ("Save the current file before…").
- Switching bridges preserves an unsaved draft. Return to its original bridge to save, reload or run a command.
- Close, Back and Ctrl+Q keep the file open until you save or explicitly run `discard`. Wait for pending saves to finish.

**Keys** (hardware keyboard; `bindings.json` can change them): `Ctrl+S` save, `Ctrl+F` find, `Ctrl+N`/`Ctrl+P` next/previous match, `Ctrl+L` go to line, `Ctrl+Z`/`Ctrl+Y` undo/redo, `Ctrl+D` duplicate line, `Ctrl+K` cut line, `Alt+Up`/`Down` move line, `Alt+/` comment, `Shift+Tab` dedent, `Alt+Z` wrap, `Ctrl+E` command bar, `Alt+E` shell bar, `Ctrl+G` help, `Ctrl++`/`-`/`0` zoom, `Ctrl+R` reload, `Ctrl+O` Files, `Ctrl+Q` close (refused with unsaved changes). In a bar: Tab completes, Up/Down recall, Esc closes.

## Shell

A real terminal (VT100, 1500 lines of scrollback) on the bridge machine.

**Toolbar:**
- **"Shell" / "<Agent> TUI":** switches between a login shell and the selected agent's own terminal UI (`agy`, `claude`, `codex` or `kimi`). Local models have no TUI.
  - The agent TUI is useful for things the chat doesn't expose, such as Kimi sign-in or agent-native menus.
- **"Tasks":** opens "Build & test", the project's commands with a "Run" button each (also `/tasks` or `/task` in Chat, synced to the conversation's folder). Needs a current bridge.
  - The folder row above the commands identifies the project. If no commands are found, the setup button stays visible below the message.
  - Each task runs in a shell tab named after it, without the agent; the next run reuses that tab.
  - Naron detects build, run and test commands from Cargo, npm/pnpm/yarn/bun, Go, Gradle, .NET, Zig, CMake, Python, just and Make files, in the nearest project folder at or above the open shell's current folder (when opened from Shell) or the conversation's folder (when opened with `/tasks`, `/task`, or from elsewhere).
  - `.agents/tasks.json` in the project folder adds to or replaces them: `{"test": "cargo test --workspace", "lint": "cargo clippy", "run": null}`. One-line shell commands, run in the project folder; `null` hides a detected one. Agents keep this file up to date themselves; "Edit" opens it.
  - `Alt+Shift+C` / `R` / `T` build, run and test directly.
- **"+ Shell":** opens another persistent shell.
  - With two or more shells, a "Shell N ▾" picker appears.
  - "Close tab" detaches a shell (not Shell 1).
  - Needs a bridge that supports multiple shells.
- **"Kbd":**
  - Off: you type into an input bar ("Command…") and send whole lines. Sending it empty sends Enter.
  - On ("Kbd: ON"): keys go straight to the terminal.
- **"Ctrl":** a sticky modifier for the next key (e.g. Ctrl, then R for history search).
- **Extra keys:**
  - The command field colours commands, options, strings and variables as you type, and suggests programs, files, folders, `$VARIABLES` and common subcommands above it. Tap one, or press Tab (Up/Down to choose) on a hardware keyboard; Enter always sends. Needs a current bridge and a Linux or Termux host.
  - Shell: Ctrl+C, Tab, Esc, arrows, Enter. The Tab button sends the draft and then switches to direct mode so Bash completion works.
  - Agent TUI: Ctrl+K (approve), Ctrl+C, Esc, Tab, arrows, "/model", "/usage", Enter, Ctrl+L.
  - These keys, plus Kbd and Ctrl, hide when a hardware keyboard is connected.
- **"A−"/"A+":** zoom; pinch also zooms.
- **"Restart":** restarts the process.
- **"Bash"** (shell tabs, only when the default shell is not Bash): switches the shell tabs between the default shell and Bash.

**Scrolling:** drag to scroll back. The "↑ N lines" badge jumps back to the prompt.

**Copy and paste:**
- Text in the terminal grid can't be selected.
- Paste through the input bar (a normal Android text field), or with `Ctrl+Shift+V` on a hardware keyboard.

**Prompt:** Naron's Bash prompt shows `path · git branch (changes) · language ❯`.

**When the process ends:** a strip shows "Session ended (exit N)." with Restart.

## Git

Three modes, switched at the left of the toolbar (hardware keys `1` `2` `3`, `V` for the next one): **Chart**, **Issues** and **PRs** (MRs on GitLab).

**Repository:** the folder key in the toolbar shows which one is in use, by default the `origin` of the current folder. Tap it to choose another remote, a repository used before, a folder, `owner/name` or a GitHub/GitLab address. The choice is kept for that folder and applies to all three modes; a repository that isn't checked out on the host has no chart.

### Chart

**Sync** (hardware key `s`) pulls the current branch from origin (fast-forward only), then pushes its commits. A new branch is published directly. The selected graph row does not affect Sync. After a failure, "Ask agent to rebase and sync" starts and focuses a new CLI chat in that repository to handle the retry.

Visualizes the repository's commit and branch graph (`/git`, `Alt+G`).
- **Changed files card (top):** shows the files modified, added, deleted, or renamed in the last tapped commit with `+N -M` counts. Tapping a file opens its parent-vs-commit diff directly in the Editor's **Diff** viewer.
- **Commit graph (bottom):** shows curved branch/merge lanes, ref badges (`HEAD`, branches, remotes, tags), commit subjects, and short hashes. Tapping a commit loads its changed files at the top.
- **Hardware keys:** `Tab` switches selection between the changed-files card and the commit graph, `↑`/`↓` or `j`/`k` move within the active list, `Enter` opens the selected file diff (or jumps to the files list), `c` checks out the selected commit or branch, `y` copies the selected commit hash, `r` refreshes.

### Issues and PRs

Lists of issues and pull requests (`/issues [number]`, `/prs [number]`, `Alt+Shift+I`, `Alt+Shift+U`), with "Open", "Closed" and "All" and a search field (Enter asks the server). Creating, closing and merging are left to the website ("Browser").
- **Sign-in:** the host's own `gh` (GitHub) or `glab` (GitLab) CLI holds it: run `gh auth login` or `glab auth login` in a terminal there. Without it, public repositories can be read, but reviews can't be posted.
- **An issue** shows its text and comments. "Insight" has the current agent read the issue and the code and explain the cause; "Debug further" traces it.
- **A pull request** shows its text, comments and every changed file as a diff on the page. "Review" has the agent review it: its findings stand at their lines in the diff. Tick the ones to keep, then "Post N comments" sends them with the summary to the server. Nothing is posted before that.
- **Ask about lines:** tap a line of the diff (a second tap takes in the lines between), or "Ask about this file". The answer stays under the lines and can join the review.
- **The agent works carefully here:** in a mode that asks before changing anything (Manual, Plan or Suggest), in a chat of its own. "Open chat" shows it, and "Answer" appears when it waits for you.
- **"Fix in chat"** opens the chat in your usual mode with a request to fix the issue or the findings, for you to send.
- **Hardware keys:** `↑`/`↓` or `j`/`k` move, `Enter` opens an item or a file, `Esc` goes back, `f` filter, `r` refresh, `i` insight or review, `d` debug, `x` fix in chat, `g` open chat, `a` ask about the file, `n`/`p` next and previous finding, `o` browser.

## naron-edit

`naron-edit <file>` opens a file in Naron's Editor (Vis).
- **In an Naron Shell tab:** it's a shell function.
- **In the Termux app:** it's a script that brings Naron to the front, switches to the Phone bridge and opens the file.

Agents can suggest it as a quick way for the user to look at or edit a file.

## naron-run

`naron-run <program> [arguments]` runs a Linux program or script in a Naron Shell tab (a Bash function, not in the Termux app).
- **Regular Linux (glibc) builds** for the phone's own processor run on Termux's glibc through proot. The first one asks to install those libraries.
- **Static and Termux builds** run directly. Scripts run through the interpreter their `#!` line names.
- From shared storage (Downloads) it runs a temporary copy, because Android doesn't start programs from there. Programs that need files next to them should be moved to Termux's home first.
- It refuses other processors' builds, 32-bit builds and musl builds, and says why. Programs with a window (AppImage, desktop apps) don't work: there is no display.
- "Open with Naron" on a program in another Android app types the command into the Shell tab without starting it.
