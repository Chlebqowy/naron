# Naron

[Install Naron](https://chlebqowy.github.io/naron/) with Obtainium, the developer’s F-Droid repository, or the signed APK. [Release and signing notes](docs/fdroid/README.md).

A mobile-first Android client (60 fps native Rust/egui) and lightweight zero-native-dep bridge for **Claude Code (`claude`)**, **OpenAI Codex (`codex`)**, **Antigravity (`agy`)**, **Kimi Code (`kimi`)**, **Direct APIs**, and **PC-only Local LLMs** (`Ollama` / `coder`). Also pairs with **Acrux AI** (desktop companion) and **Meissa**.

## Demo

<p align="center">
  <a href="https://chlebqowy.github.io/naron/#demo">
    <img src="site/demo-poster.webp" alt="Watch the 23-second Naron Android demo: prompt, streaming response, tool approval card, Allow once, Editor diff gutter, and Shell" width="320">
  </a>
</p>

<p align="center">
  <b><a href="https://chlebqowy.github.io/naron/#demo">Watch the 23s Android demo</a></b> · <a href="site/demo.mp4">Direct MP4 (1080×2400, 60 fps)</a><br>
  <sub>Prompt → streaming response → tool approval card → tapping Allow once → Editor diff gutter &amp; Shell</sub>
</p>

## Screenshots

| Naron (Dark) · Antigravity (Chat) | Black Hole · Codex (Editor / micro) | Aurora Light · Claude (Home) | Slate · Local (Shell Terminal) |
| :---: | :---: | :---: | :---: |
| ![Naron Dark Chat with Antigravity](docs/screenshots/naron-agy.png) | ![Black Hole micro Editor with Codex](docs/screenshots/black-hole-codex.png) | ![Aurora Light Home with Claude Code](docs/screenshots/aurora-claude.png) | ![Slate Shell Terminal with Local LLM](docs/screenshots/slate-local.png) |

## Highlights

- **Highly integrated environment**: AI chat, file manager, code editor and terminal emulator, all in one app with a consistent visual style.
- **Multi-agent workspace**: Switch between **Claude Code**, **OpenAI Codex**, **Antigravity**, **Kimi Code**, **Direct APIs** (Anthropic, OpenAI, Gemini, Kimi, or custom OpenAI-compatible), and (when connected to a PC bridge) **Local LLM** (`Ollama` / `coder`) with live OKLCH palette transitions, per-agent 3D planetary home scenes, and real-time streaming.
- **Naron (Rust + egui on GPU)**: Native Android app (`io.github.chlebqowy.naron`) drawn by `egui` 0.37 (`eframe` + `GameActivity` + GLES `glow`) at 60 fps with native Android `EditText` overlays for system-native text editing, selection handles, magnifier, and IME support.
- **Built for security**: Open-source MIT license, local-only official CLIs, encrypted HTTPS/WSS peer links with **TLS certificate pinning** (remote plaintext refused), and **AndroidKeyStore AES-256-GCM** encryption at rest for Direct API keys (`allowBackup` disabled).
- **Any-to-any connections**:
  - **Phone ↔ Local Termux** (`127.0.0.1:8787`)
  - **Phone ↔ PC** over LAN or Tailscale using the included PC bridge (`bridge/start-pc.ps1` / `node server.mjs --lan`)
  - **Phone ↔ Phone** (`naron-start-bridge --lan` or one-tap **Enable LAN hosting** + QR pairing in Settings)
  - **PC ↔ PC** (multiple peer targets with Bearer token auth)
- **Native Chat · Files · Editor · Shell tabs**:
  - **Chat**: Markdown with syntax-highlighted fenced code blocks, collapsible thinking blocks, categorized tool-call cards with nested sub-agents, plan step timelines, tool approvals & `AskUserQuestion` cards, slash commands, model/mode/effort pills, and rolling 5h/7d usage meters.
  - **Files**: Browse bridge files, open them in Editor, add file paths to the chat draft, run Linux programs and scripts in the Shell tab, and move files to the hidden `~/.naron-trash` directory on the bridge host.
  - **Shell**: Persistent VT100 PTYs (`/ws/tui`) with theme- and agent-synced ANSI palettes, touch keys, and scrollback.
  - **Editor**: Visual GUI editor (monospace native editing, Undo/Redo, Find, Wrap, syntax preview) with 1-tap switching to the Terminal Editor (`micro` / `$VISUAL` / `$EDITOR`).
- **Voice**: Dictate a message and have replies read aloud as they stream, each switched from the message box, in many languages; a missing one installs itself. A linked PC running Acrux recognises and speaks for the phone, otherwise the phone's own speech services do.
- **Drive mode and Android Auto**. Grant microphone access once on the phone while parked. Opening Naron in Android Auto starts drive mode automatically. Leaving the screen pauses car-started listening. Use voice or the car dock to switch sessions, providers, models and effort. The car shows a voice wave without a transcript. Say "Wait for Hey Naron" during listening to enter on-device wake mode, then say "Hey Naron" separately before dictating. Car prompts are read-only and can use web tools.
- **Car preferences**. Under Settings → Agents → Car, choose a separate agent, model and effort. The car provider menu can save the current combination too. Phone Sessions has a Car shortcut and drive toggle. Car Sessions switches between Local and Cloud. Night mode uses Black Hole automatically.
- **Claude Remote Control (`claude rc`)**: Start/stop `claude remote-control` on a supported PC bridge or join an existing session via `/rc <link>`.
- **Cloud Conversations & Config Sync**: Multi-location Git conversation sync (`~/.naron-cloud`) and cross-agent instruction/config sync (`CLAUDE.md` / `GEMINI.md` / `AGENTS.md`).
- **Optional Termux Rice**: One-tap Starship capsule prompt, `ble.sh`, `fastfetch` greeting, `eza`/`bat`/`fzf` theme, and JetBrains Mono Nerd Font synced to your active Naron theme and agent (with full backup & restore).

## 3 ways to run it (no building)

Grab the signed Android APK from [chlebqowy.github.io/naron](https://chlebqowy.github.io/naron/) (Obtainium, F-Droid repo, or direct APK) and pick the setup that fits you:

1. **Direct API (30 seconds, no Termux or PC needed)** — Open **Settings → Accounts → Direct APIs**, paste an Anthropic, OpenAI, Google Gemini, Moonshot Kimi, or custom OpenAI-compatible key, and start chatting right away. Keys are encrypted at rest with `AndroidKeyStore` (AES-256-GCM).
2. **PC Bridge (LAN / Tailscale)** — Run the zero-native-dep bridge on your computer (`bridge/start-pc.ps1` on Windows or `node server.mjs --lan --print-pairing` on Linux/macOS — see [Bridge](#bridge) below) or pair with **Acrux AI**, then paste the invitation link in **Settings → Bridges**. Uses HTTPS/WSS with TLS certificate pinning to drive full CLIs (`claude`, `codex`, `agy`, `kimi`, `ollama`) on your PC.
3. **On-phone Termux (full local CLIs)** — Install Termux from F-Droid, grant Termux command access, and run the one-line setup shown inside Naron to run official agent CLIs, file manager, editor, and shells directly on your phone with no PC required.

## Android Prerequisites (On-phone Termux only)

Running Naron locally on Android requires:

1. **Termux from F-Droid** (or [Termux GitHub Releases](https://github.com/termux/termux-app/releases)) — **do not install Termux from Google Play** (the Play Store build is outdated and breaks `pkg`, glibc, and `RUN_COMMAND`).
2. **Termux command access** — grant Naron the *Run commands in Termux* permission when Android prompts. Naron's first-time setup (**On this phone**) walks through every step and detects what is already done; it gives you one command to paste in Termux to enable `allow-external-apps`. You can pick several agents, and Naron installs and signs in to them one after another.
3. **Optional shared storage access** — run `termux-setup-storage` in Termux and grant storage permission if you want agents to work with shared files.

> **Automatic bridge updates:** Naron bundles the matching `bridge/` scripts inside the Android APK. After initial setup, whenever you update Naron to a newer version, it automatically syncs the updated bridge files into Termux and restarts `termux-setup.sh` for you.

## Naron Testing

Naron Testing (`io.github.chlebqowy.naron.test`) is a **separate app, not a nightly build**. It installs next to Naron without replacing or updating it, and is for trying changes before a release.

- **Separate:** its settings and data in the app, its folders in Termux (`~/.local/share/naron-testing` and `~/.local/state/naron-testing`), its bridge ports (8797 and 8798 instead of 8787 and 8788), and its `naron-testing-start-bridge` and `naron-testing-edit` commands. It does not start with the phone.
- **Shared, so it can break things:** Termux's packages, the agent CLIs with their sign-ins and settings, and the terminal look. Changing them in Naron Testing changes them for Naron as well.
- Build it with `-PnaronIdSuffix=.test` (debug build). Releases signed with a debug key cannot be pinned by certificate in Obtainium.

Naron keeps its Termux files in the XDG folders by default (`~/.local/share/naron/launcher`, `~/.local/state/naron`). An install that already has its launcher in `~/.naron` keeps using it: one folder is chosen per install and never mixed (`node tools/launcher-dir-test.mjs`).

## Building:

### Android
1. Install **Termux** from F-Droid or GitHub Releases and open it once.
2. Build and install both APKs (`app-web-debug.apk` and `app-native-debug.apk`):
   ```powershell
   powershell -ExecutionPolicy Bypass -File android/build-apk.ps1 -Install
   ```
3. Open Naron and choose **On this phone**. Naron shows one step at a time (pick agents, Termux, permission, one command to paste, bridge, agents, sign-in), skips what is done and carries on by itself when you come back from another app. Nothing needs a Retry.

Already running agents on a computer? Choose **On my computer** and scan the QR code that Acrux (Settings → Bridges → *Pair another device* → *Start sharing*) or the standalone bridge (`--lan --print-pairing`) shows, then confirm the code on both devices.

If Android kills the phone bridge, Termux starts it again, and if the whole of Termux was closed, Naron asks it to start the bridge while the app is open. After an unexpected drop Naron shows which Android settings to change. The previous run's log is `naron/bridge.log.old` under `$XDG_STATE_HOME` (defaults to `~/.local/state`). **Settings → Bridges** has shortcuts to the Android settings below.

The bridge holds Termux's wake lock while it runs, so agents keep working with the screen off (this uses more battery). If your phone still closes it, set Termux's battery usage to **Unrestricted**; some makers (OnePlus, Xiaomi, Samsung) also need background activity allowed, and Android 14+ has **Disable child process restrictions** in Developer options.

To let another phone or PC connect to this phone, run `naron-start-bridge --lan` in Termux.

### Desktop

```powershell
cd android-egui
cargo test
cargo run
cargo run --example screenshot -- --hash "state=populated&agent=agy&theme=dark" --size 412x915 --scale 2 --out shots/preview.png
```

## Version numbers

Naron doesn't use SemVer. A version is `A.B.C+D`, and the number that changes tells you how big the release is:

| Part | Release contains |
|---|---|
| `A` | Major features, or a symbolic milestone once many features have piled up since the last one |
| `B` | Sizable features, not enough for `A` |
| `C` | A few small features |
| `+D` | Only small sets of fixes |

Development previews use a `-pre` suffix, for example `3.3.0-pre` in Cargo and npm and `3.3-pre` on Android. They use the base version code and stay out of the stable downloads.

The biggest change in a release decides which part goes up, and the parts after it reset to zero. `A.B` is always written; a zero `C` or `D` is left out: `3.0`, `2.4`, `2.4+1`, `2.4.1`, `2.4.1+3`. Releases up to 2.2.1 were numbered before this scheme.

Compatibility has its own two numbers, separate from the version. Each goes up by one when that connection breaks or gains features; a difference never blocks connecting, it tells you which side to update. They are shown in Settings → About.

| Number | Raise it when | Defined in |
|---|---|---|
| `B` | The connection between app and bridge breaks or gains a feature | `BRIDGE_COMPAT` in `android-egui/src/version.rs` and `bridge/server.mjs` |
| `P` | The PC/phone link breaks or gains a feature | `PEER_COMPAT` in `android-egui/src/version.rs` **and** in `src/lib.rs` of the Acrux repo (always the same number) |

## Bridge
The app can connect to a PC. You can either connect with the unreleased Sol app, with claude rc or like this

```powershell
# Windows PowerShell
cd bridge
.\start-pc.ps1
```

```bash
# Linux / macOS
cd bridge
npm install --omit=dev
token="$(openssl rand -hex 32)"
printf 'Pairing token: %s\n' "$token"
NARON_TOKEN="$token" node server.mjs --lan --port 8787 --print-pairing
```

For the standalone bridge, paste the complete printed invitation in **Settings → Bridges** in Naron. The invitation includes the HTTPS address, certificate fingerprint, and bearer token. For an active Meissa chat, run Meissa, paste its invitation, and confirm the matching code on both devices.

Termux phone-to-phone sharing uses HTTPS on port `8788` by default. Open **Settings → Bridges**, enable LAN hosting, and share the new invitation. Its local connection stays on `127.0.0.1:8787`. Re-pair older HTTP peers and any peer whose host certificate changes.

For the legacy WebView, configure the Pocket bridge with `NARON_TLS_CERT` and `NARON_TLS_KEY` pointing to PEM files for a certificate trusted by Android. Use an HTTPS address that matches the certificate and the bearer token. Naron can use the generated certificate directly through its fingerprint-bearing link.


## Themes & Customisation

- **Built-in**: `Naron (Dark)`, `Black Hole`, `Starlight (Light)`, `Aurora Light`, `Slate`, and `Custom` (live hex color pickers in Settings → Look, including a full color scheme for each agent).
- **Optional Chezmoi integration**: Disabled by default for clean out-of-the-box installs. To enable it on a machine with `~/.config/naron/theme.css`, create `~/.config/naron/config.json`:
  ```json
  { "enableChezmoiTheme": true }
  ```

## Security, Privacy, License & Transparency

- **License**: Released under the [MIT License](LICENSE). See [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for bundled fonts and third-party libraries.
- **Bring Your Own CLIs & Accounts**: Naron does **not** bundle, redistribute, or proxy proprietary AI binaries, API keys, or OAuth credentials. You install and authenticate official CLIs (`agy`, `claude`, `codex`, `kimi`, `ollama`) locally on your own devices under each provider's respective Terms of Service.
- **Encrypted Peer Links & TLS Certificate Pinning**: LAN and Tailscale connections use HTTPS/WSS with certificate fingerprint pinning (clients refuse remote plaintext) and one-time 6-digit pairing / per-device hashed tokens.
- **Hardware-Backed Key Storage**: Direct API keys on Android are encrypted at rest with `AndroidKeyStore` AES-256-GCM, and Android cloud backup (`allowBackup`) is disabled.
- **Local-only Usage Estimation**: Rolling 5h/7d usage meters are computed strictly from local transcript files on your own machine—no undocumented third-party OAuth endpoints are queried.
- **Trademarks**: Google Antigravity, Anthropic Claude / Claude Code, OpenAI Codex, Moonshot Kimi, and Ollama are trademarks of their respective owners. Naron is an independent open-source project and is not affiliated with or endorsed by them.

> [!NOTE]
> **AI-assisted development transparency:** This project is **mostly vibe-coded** with AI coding agents, even where individual git commits do not have agents explicitly marked in the commit trailers. Not all of the code has been read by a human, though the app is actively used and tested daily.
