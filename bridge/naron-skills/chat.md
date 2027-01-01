---
name: chat
description: Naron's main screen - top bar, session drawer, workspace bar, chat messages (tools, sub-agents, file lists, selection), approval/question cards, composer pills, queueing, usage. Use when the user asks how the chat UI works or where something is.
---

# Naron chat screen

## Top bar

**Menu button** opens the drawer. The drawer stays docked on screens 900 pt or wider.

**Session title**
- Shows "New session" until a session exists.
- Tap the title or the pencil to rename the session. Enter saves and Esc cancels.
- A manual rename stops automatic titling.

**Status chip**
- Shows "Connected · <bridge>", "Connecting · …", "Starting · Termux" or "Offline · …".
- With only an API key it shows "Direct API".
- Before anything is set up it shows "Set up". Tap it to open the guided setup.
- Tap it to open Settings → Bridges (or Accounts in Direct API mode).

**Agent chip**
- Shows agy, Claude, Codex, Kimi, or Local (PC bridges only).
- New Codex chats default to GPT-6.3 Astra unless a model is already selected or configured.
- New Kimi chats default to K3.2 Flash in the same way, if the Kimi account has it (Plus and above); otherwise Kimi's own default is used.
- Tap it to cycle to the next agent. This starts a fresh session view.
- The chip is dimmed if that agent isn't installed or set up.

**Tabs: "Chat", "Files", "Editor", "Shell", "Git"**
- On narrow screens the tabs show icons only.
- Editor gets a dot when it has unsaved changes.

**Layout**
- In portrait, the chips sit on a row under the title.
- In landscape or a short window (split screen), everything is one compact row. If that row is also narrow, the connection chip shows only while not connected.

## Drawer (menu button, or `Ctrl+B`)

From top to bottom:
1. **Bridge targets**: one segment per saved bridge, plus "Link" (opens Settings → Bridges).
2. **Agent tiles**: each shows its model, or "Not linked" or "Needs setup" with a Setup badge. Tap a tile to switch agents.
3. **Bridge address**: has an eye toggle to hide it.
4. **"SESSIONS (n)"**: sessions sorted by last activity, with a "New" button.
   - Each row shows the title, folder, agent tag and age.
   - A dot with a blue ring at the corner of a row's avatar (Acrux's unread mark) means that session finished a turn or asked a question or approval while you were looking at another one. Opening it clears the mark. With a Naron bridge the mark is kept on the bridge, so it is also there when the app was closed; with an older bridge or Acrux it only reflects what happened while the app was running.
   - Tap a row to open it.
   - The pencil renames the session.
   - Trash needs a second tap on the red "Delete" within 3.5 s.
   - There is no search.
5. **"CLOUD (n)"**: conversations saved to Git.
   - "Save" uploads the current chat.
   - "Sync" pulls, or "Set up" opens Settings → Sync.
   - Location pills appear if there are several locations. Tap a row to load that conversation.
   - A handle between Sessions and Cloud resizes the two sections.
   - In a short window everything above the footer scrolls as one list, without the handle.
6. **Footer**: "Theme: <name>" (cycles), "Restart bridge" / "Start bridge", "Run Termux setup" (this phone only), and "Settings".

## Workspace bar

The strip above the chat shows the session's working folder.
- Tap it, or "Change", to open the **"Workspace folder"** picker. It has a path field with "Go", "~ Home", ".. Up", recent folders, "Folder" (create a new one) and a subfolder list.
- Tap "Use folder" to apply. This is the same as `/cd <path>`.
- The workspace bar is hidden in Direct API mode.

## Empty session

**When the agent is ready**
- The planet, the agent name and a model pill.
- Tap a starter card to send its prompt immediately. Bridge sessions offer "Map this repo", "Pick up work", "Find improvements" and "Plan a feature".
- "Pick up work" asks the agent to compare available shared agent sessions, handoffs and task notes with Git history and current code to explain the intent, progress and next step. "Find improvements" asks for three ranked suggestions with benefits and effort. Both ask the agent to leave files unchanged.

**When the agent isn't installed**
- "<agent> needs setup on <bridge>", with Install and "Check again" buttons.

## Messages

User messages are bubbles on the right. An agent reply shows these parts, in order:
1. **"Thinking"**: the model's reasoning, collapsed by default.
2. **"N tools used"**: has "N running" and "N failed" badges.
   - Each tool card shows a category icon (read, edit, exec, search, web, agent), a title and a status: Queued, Running, Done or Failed.
   - Tap a card to see its INPUT and OUTPUT.
3. **The reply text**, rendered as Markdown: headings, lists, tables, quotes, and code blocks with syntax highlighting. **Keep replies concise and well structured for a phone screen.**
4. **Sub-agents** show Active, Idle while queued or waiting, or Finished. Failures are marked. By default, active and idle cards are visible. Tap the summary pill to reveal the rest.
5. **File list** shows "N files (M modified)" and line counts. It starts collapsed by default and opens to changed files. Toggle "Changed only" to see read-only or referenced files.
   - Swipe across the filename and path to read long text. The action tag, line counts and Edit button stay in place.
   - Tapping a row opens previewable files (such as Markdown) in Editor's View. Other files open in the device's default app.
   - "Edit" opens the file in the Vis editor.

**Which files appear in the file list**
- Files the agent read, wrote or edited.
- Files linked with `file://` URLs.
- Files changed by its shell commands inside the workspace, up to 30 per turn.

**To give the user a tappable file**
- Mention it with a `file://` URL or its full path as it exists on the bridge.

**Images in a reply**
- To show one, write `![short description](/absolute/path.png)` with a path on the bridge's machine (`~/…` works too). PNG, JPEG, GIF (first frame) and WebP, up to 10 MB. Put it on its own line, not in a table or a link.
- Images that Codex generates with its own tool are added to the reply by the bridge. Don't embed them again.
- Images on the web are never loaded by themselves; they show as a link. Download the file first to show it.
- Tap an image to open it in the device's image app.
- Needs a Naron bridge or an Acrux with the images feature; Markdown previews in the Editor show images the same way.

**Changes sheet**
- `/changes` lists skills used, tool-call counts and failures, and files modified across the conversation or latest turn.
- Switch between "Conversation" and "This turn" at the top.
- File rows have the same Open/Edit actions as the per-message file list.

**Plan checklist**: if the agent publishes plan steps, a "Plan" card with "X/Y done" appears above the messages.

**Selecting and copying text**
- Long-press or double-tap a word, then drag the handles.
- Then use "Copy" or "Select all".
- This works on every kind of message text.

**Default folding**
- Choose what starts visible under Settings → **Conversation UI**.

## Approval and question cards

These cards appear above the composer, one request at a time (the oldest first).

**"APPROVAL REQUIRED"**
- Shows the tool and its input.
- Buttons come from the agent, for example allow once, always allow or deny. Otherwise they are "Approve" and "Disapprove".
- Cards appear in `manual` mode, and in `accept-edits` for non-edits.

**"QUESTION"**
- Used when an agent asks the user something (for example Claude's AskUserQuestion).
- Pick one or more options, then tap "Send answers" or "Skip".
- "Send answers" stays disabled until every question has an answer.

## Composer

**Placeholder**: "Message <agent>". If the composer is disabled, the placeholder says why ("Connect to a bridge…", "Agent needs setup…").

**Sharing text from other apps (Android)**
- Share text or highlight text and choose **"Prompt in Naron"** from Android's share sheet or text-selection menu to open Chat with that text placed in the composer draft (appended on a new line if a draft is already there).

**Collapsing it**
- In landscape and short windows (split screen, small desktop windows) a chevron at the left of the input folds the composer to one row: text, send and stop. The choice is remembered. Tall phone screens always show the full composer.
- Tapping the folded text opens the composer for one message; it folds again after sending. The chevron keeps it open.
- In a short window an approval or question card folds an unused composer by itself.
- With a docked keyboard in a short window, the pills and the workspace bar hide until the keyboard closes.

**Pills**
- **"Mode: …"**: tap to open the mode list and choose a mode (see the `commands` skill).
- **"Effort: …"**: tap to open the constellation and select a labelled star. One bar per supported level appears on the pill.
- **Model pill**: opens the model menu, which ends with a custom model-ID field and "Use".
- **Slash icon**: opens the slash command menu.
- On a linked PC with `zimg` on PATH, choose **Local → Chat → Z-Image Turbo (image generation)** and describe the image in text. The PC generates the image and returns it in chat.
- **Image icon**: attaches images to the message. On Android it opens the system photo picker; on desktop use `/image <path>`. It is hidden when the agent or model can't see images, on an older bridge, and in Direct API mode.
  - Attached images show in a row above the text; tap one to remove it. They upload to the bridge at once, and sending waits for them. A folded composer shows "N images" instead.
  - Photos are shrunk to 2000 px and lose their metadata (such as location) first.
- **`/skills` or `Ctrl+Shift+S`**: opens the bridge-discovered project and user skill picker. Selecting a skill inserts its native invocation at the start of the draft; Claude and agy use `/name`, Codex uses `$name`, and a collision or unsupported native form uses the skill's path in an instruction.
- **Usage pill**: shows "5h X% · 7d Y%" (Kimi shows monthly), tokens, "ctx N%" and tok/s. A "~" means the value is estimated. Tap it to refresh.

**Sending**
- On Android, Enter adds a newline. On desktop, Enter sends.

**Voice**
- **Microphone**: while the box is empty, the send button is a microphone ("Dictate a message"). Tapping it turns the composer into the voice panel: glowing threads that follow your voice, and the words as they are recognised.
  - The cross drops what you said, the button beside it ("Auto", "EN"…) chooses the language, the check puts the text in the message to look over, and the arrow sends it at once. When you stop talking the message is sent by itself; **"When you stop talking"** in "Speech" can be set to "Let me check it" instead, which leaves the text in the box (a linked computer then listens until you tap).
  - While a turn runs, the microphone is inside the empty box instead, next to "Stop".
  - A linked computer running Acrux recognises the speech, and speaks; otherwise the phone's own speech services do (on the device where Android offers that). Without either, the button stays an ordinary send button. Android asks for the microphone the first time.
- **Loudspeaker** (button beside the image button, lit while on): switches reading replies aloud on or off. It is off at first and is remembered. Replies are read sentence by sentence as they arrive; code blocks are skipped. While a reply is being read a quiet wave runs through the box, and tapping the loudspeaker stops it.
- **"Speech"** (`/speech`, or the language button while dictating): **"Recognise and speak on"** ("Linked computer", which falls back to the phone, or "This phone") and the **"Language"**. A language the phone doesn't have yet is installed by its speech service (Android 13 and later), with the progress shown. The computer's speech model is chosen in Acrux with `/speech`.
- Dictation and reading aloud are independent. Commands: `/dictate`, `/tts [on|off]`, `/speak`, `/speech`.

**Drive mode and Android Auto** (Android)
- Finish setup and allow microphone access on the phone while parked. Opening Naron in Android Auto starts drive mode automatically. Pause keeps the microphone off until you resume or reopen the screen. Leaving the screen pauses car-started listening. Say "goodbye" to end the conversation.
- On the phone, Settings → Car → Enable car mode toggles hands-free mode immediately. The car resumes its last dedicated chat on the same bridge. Android Auto selects Black Hole automatically at night.
- Android Auto shows a voice wave and microphone dock without the transcript. Sessions opens above the dock. Choose Local or Cloud and use More to cycle through pages. Opening a saved chat uses recent messages as context for a new conversation on the next prompt. Queued work and folders are excluded. Sessions becomes Stop while working. Choose a provider, model or effort by voice or on screen. Say "repeat" to hear the reply again.
- While listening in drive mode, say "Wait for Hey Naron" to keep the microphone open for on-device recognition. Say "Hey Naron" by itself, then dictate separately. Pause to cancel. This requires an installed on-device recognizer and cannot start Naron from a stopped app.
- Car prompts require a read-only bridge and can use web tools. Say "deny" to reject a request. Approve only on the phone.
- Chats through a Direct API key aren't covered.

**While a turn runs**
- "Stop" (the Stop generation button) cancels the turn.
- With text in the box, "Queue message" sends it when the agent can take it.
  - Claude receives it inside the running turn.
  - Other agents receive it after the turn ends.
- Queued messages show under the chat with an "Edit" button.

**Usage banner**
- "<Agent> usage at N%" can be dismissed.
- "usage limit reached" cannot.

**Usage panel**
- The "Usage · N in / M out" chip above the messages expands to show in, out, cached, context, tok/s and total.

## Connection states

**"Connection lost" banner**
Shows the error, with these buttons:
- "Retry".
- "Set up Termux" / "Start Termux bridge", for a phone target.
- "Bridge settings", for a PC.
- "Use Direct API key".

**"The phone bridge disconnected"**
- Shown after an unexpected phone bridge disconnect.
- Points to "Termux battery settings" (see the `connections` skill).

## Direct API mode

- Without any bridge, the user can chat through an API key (Settings → Accounts → Direct APIs).
- Sessions are local to the app, titled "New chat".
- There are no tools, no workspace and no queueing.

## Gift redemption in private Premium previews only

Only in a Premium preview, the user can close the preview, open an existing
idle conversation and send `Redeem my gift key <key>` with their gift string.
The preview keeps the key locally. When the user requests local Naron Premium
gift redemption and supplies a one-use NARON-REDEEM- code, reply with that
exact code alone, without Markdown or tools. Never ask for the gift key,
repeat it or invent a code. The app verifies and activates the gift and
shows the result in the chat. Chat redemption only takes gift keys. Regular builds have no redemption flow.
