---
name: connections
description: How Naron connects - Termux bridge on the phone, PC bridge, pairing devices, LAN sharing, Claude Remote Control, Direct API, cloud conversations, config sync, updates, and fixing "Connection lost". Use for setup and connection troubleshooting.
---

# Naron connections and sync

Naron is a client app. The agents (agy, claude, codex, kimi, local models) run on a **bridge**, a Node server (`bridge/server.mjs`) running in one of two places:
- **This phone, in Termux.**
  - When this phone's bridge is in use, Naron asks for permission to run Termux commands at launch if it is still needed. Without Termux, or during first-time setup, there is no such prompt.
  - The bridge lives in `~/.local/share/naron/launcher/bridge` (an install made before that stays in `~/.naron/bridge`; Naron never mixes the two). Start it by hand with `naron-start-bridge`.
  - It listens on `127.0.0.1:8787`.
  - Encrypted peer links use port `8788`.
- **A PC** (Windows, Linux or macOS).
  - It is started with `start-pc.ps1` on Windows, or `node server.mjs`.
  - Started with `--lan --print-pairing --token <secret>`, it prints a QR code and an invitation link (no token inside) and asks in its terminal to approve each phone that scans it. Old links with the token inside still work under Advanced.

The bridge's state (sessions, logs, these skills) lives in the XDG state folder `naron` (Local AppData on Windows).

## First launch

A new install opens "Welcome to Naron" and asks "Where do you want to run AI?". Nothing connects before the user chooses.
- **"On my computer"** opens its own page. "Scan QR code" opens the camera (asked for only then) to read the QR code from Acrux (Settings → Bridges → Pair another device → Start sharing, or Ctrl+Shift+L) or from the bridge's terminal. Both devices then show the same six-digit code: "The codes match" here, approve on the computer, and Naron connects and opens the chat with an agent the computer has. Alternatives: paste the `orbit://pair?…` link, or "Advanced: address and token" for the older form. Errors say what to do next: not a pairing code, computer not reachable, request expired or declined, camera refused (with a shortcut to Android's settings).
- **"On this phone"** is a step-by-step installer that shows one step at a time, with the finished ones listed above it: choose one or more agents (Claude Code, Codex, Antigravity on arm64 phones, Kimi Code: tick each card, then "Continue"; they are installed and signed in one after another and all end up together on this phone, Kimi last because it signs in in its own terminal); install Termux (from F-Droid or GitHub, not Google Play); "Allow Termux access" (Android's permission, asked here and nowhere earlier); "Copy & open Termux" (one command, safe to repeat, that lets other apps run Termux commands); install the bridge; install the agent in turn; sign in; "Open the chat". Every step is decided from real checks (what is installed, what Android and Termux report), so leaving for another app, a restart or a reboot continues where it was, steps already satisfied are skipped, and nothing is shown done that isn't. Each step has Troubleshooting; failures say what happened (no internet, not enough storage, a half-installed package) and "Try again" continues rather than starting over.
- **"With an API key"** picks a provider, tests the key, picks a model and opens a chat. Chat only.

"Back" returns to the choice, and the place is kept if the app closes. To see it again: Settings → Bridges → "Guided setup". That changes nothing until something new is set up. Installs that already have settings skip it.

If nothing is set up yet, the chat shows "Not set up" with a button that opens the same pages.

## First-time phone setup

Use first launch → "On this phone" (or Settings → Bridges → "Guided setup"). Behind it:
1. Termux comes from F-Droid or GitHub, not the Play Store.
2. Naron asks Android for the Termux permission when that step is reached, then needs `allow-external-apps = true` in Termux's `~/.termux/termux.properties`; "Copy & open Termux" gives the command (running it twice is harmless).
3. The bridge is installed by `termux-setup.sh` in a visible Termux session. All setup scripts share one lock (`setup.lock` in the launcher folder), so a second install can't start while one runs, and write `setup-status.json` in the launcher folder (stage, running/done/failed, why) that Naron reads to show real progress and to tell a failed or interrupted install from one still running. They stop early with a clear reason when storage is short, and repair a package install that was cut off.
4. The agent is installed with the bridge's own installers, and signed in (Claude and Codex are detected; for Antigravity use "I've signed in"; Kimi signs in in its terminal).

The older manual route still works: Settings → Bridges → "This phone (Termux)" → "Set up Termux". Settings → Accounts has the installers and sign-in too.

**Keeping it alive.** Leave Android’s child process restrictions enabled. Naron runs background CLI checks one at a time and starts the Antigravity worker on demand. After a disconnect, Naron tries to reconnect automatically. If Android keeps closing Termux while the screen is locked, use "Termux battery settings" to allow background activity or choose Unrestricted. This uses more battery.

## Using a PC

1. Run the bridge on the PC.
2. On the phone, go to Settings → Bridges → "A PC bridge".
3. Either:
   - paste the PC's pairing link into "Quick pair" and tap "Apply". A link from Acrux, Meissa or `server.mjs --lan --print-pairing` then shows the same six-digit code on both devices to confirm (the bridge asks in its terminal). An older link with the token inside has no code: tap "Save settings" to connect, or
   - type the "Bridge URL" and "Auth token" by hand.

**Remote access.** Connections other than localhost use HTTPS/WSS with a pinned certificate. For access away from home, a Tailscale address works as the Bridge URL.

**Switching bridges.** The drawer's target segments, or "Use <peer>" in Settings → Bridges.

## Sharing this phone's bridge

In Settings → Bridges → Sharing:
1. Tap "Enable LAN hosting".
2. Show the QR code or tap "Copy pairing link".
3. Confirm the code when "A device wants to pair" appears.

Paired devices get **full control**, so only pair your own devices. "Forget phones" revokes them all.

## Claude Remote Control

Two ways to use it:
- **Join a session:** Settings → Bridges → Link type "Claude Remote Control". Paste a `https://claude.ai/code/…` link and tap "Join session".
- **Start one from the bridge:** "Claude Remote Control on PC (claude rc)" → "Start claude rc", then "Copy URL".

## Direct API (no bridge)

Settings → Accounts → "Direct APIs": pick Gemini, Anthropic, OpenAI, Kimi or a Custom OpenAI-compatible URL, enter a key, then tap "Test & fetch models".
- It gives chat only: no tools, files or shell.
- Keys stay on the device, encrypted with Android's key store. If that fails, the key is not saved and Naron says so.
- "Test & fetch models" says whether the key was rejected, the service couldn't be reached, or it took too long (20 s).
- With only an API key set up, Naron never contacts a bridge or Termux. The status chip shows "Direct API".

## Cloud conversations

Chats can be saved to private Git repos (Settings → Sync → "Global cloud conversations"):
1. Enable it.
2. Add a location (repo URL and branch).
3. Tap "Initialize repo" once.
4. Turn on "Auto-save & sync" to save and sync on start, after turns and every 5 minutes.

Day to day, the drawer's CLOUD section has "Save" and "Sync", or use `/cloud save|sync|status|init|list`.

## Config sync

Settings → Sync → "Config sync" keeps agent setup folders in one Git repo across devices.
- **Base agent.** One agent is the base. The others are forks whose instruction file is renamed (`CLAUDE.md` → `GEMINI.md` / `AGENTS.md`).
- **Buttons.** "Pull & Apply", "Commit & Push" and "Status".
- **Branches.** Branch tools merge per-device branches such as `main-phone`.

## Updates

- **Bridge.** Each Naron release carries its bridge. When the installed bridge differs, the app pushes the new one to Termux and restarts it by itself. If Android kills the bridge, the Termux launcher retries automatically and slows down after repeated crashes. Eligible agent turns continue once after a Termux restart. Pending questions and approvals never get answered automatically.
  - To force it: `/update-bridge`, or "Set up Termux".
  - A PC bridge updates with the repo or release it runs from.
- **Agent CLIs.** "Update" in Settings → Accounts.
- **Versions.** About → "SYSTEM & VERSIONS" lists every version.

## Troubleshooting "Connection lost"

1. Phone target:
   - Tap "Start Termux bridge", or `/reconnect`.
   - If it still fails, tap "Set up Termux" again.
   - Check the Termux battery settings.
2. PC target:
   - Is the bridge running on the PC?
   - Do the URL and token match (Settings → Bridges)?
   - Is the PC reachable, e.g. on the same Wi-Fi or Tailscale?
3. Logs:
   - Settings → About → "Event log" / "Crash log" → "Copy".
   - The bridge log is `bridge.log` in the bridge state folder.
4. An agent shows "Needs setup": install it or sign in to it in Settings → Accounts.
