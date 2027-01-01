# Naron roadmap

## Planned

- [ ] Improve syntax highlighting in the terminal composer.
- [ ] Match the PC file list colours using `EZA_COLORS`.
- [ ] Preview SVG and PNG files in the editor.
- [ ] Preview HTML files in a built-in WebView.
- [ ] Improve how users link selected lines of code from the editor to the agent.
- [ ] Build a small extension API and GUI framework that reuse Naron’s UI components.

### Standalone Android version

- [ ] Integrate a terminal so Naron can run without Termux.
- [ ] Preinstall common terminal utilities, popular compilers, profilers and other development and testing tools.
- [ ] Support building additional tools from source.

## Possibilities

- Port Naron to jailbroken iOS devices.
- Add agent pipelines.

## Completed by release

### 2.2
- [x] Document the native visual style in AESTHETIC.md.
- [x] Stabilize the workspace picker animation and its Change label.
- [x] Preserve the original Termux backup and let users choose the pre-reapply snapshot.
- [x] Highlight the open file in Files and share styling across Files, Editor, and Shell.
- [x] Address the native source TODOs for file actions, terminal input, prompt effects, and editor chrome.
- [x] Let the Shell pill switch to the selected agent TUI and add independent Shell tabs.
- [x] Preserve composer typography during overlays, including Android Bold text.
- [x] Verified the native APK on the Nothing test phone and prepared the ARM64 and x86_64 build for upload.
### 2.2.1
  [x] Make the cursor glow actually follow the cursor instead of being centered but don't push it away from that cursor
  [x] Make app id more unique
  [x] Prepare for F-Droid
  [x] Fix custom prompt seperators, make there be multiple
  [x] Add spacing for find dialog
  [x] Add bridge guide in settings and make it easier to prioretise bridge so that google play approval is realistic if I decide to pay.
  [x] Make sure the app is completely legal, particularly with ais, even with consumer accounts
  [x] Support latest claude code, patch if impossible
  [x] Fix composer not shrinking with deleted lines or enter
  [x] Fix $shell being invalid (login instead of bash) and ripgrep giving enoent when installed, (make shell just an override for the agent commands, not global, so it doesn't break anything)
### 2.3
- [x] Open files from the Files tab in the device's default app.
- [x] Queue messages during a turn and list files changed by shell commands.
- [x] Add a terminal scrollback badge that returns to the prompt, and fix the clipped composer edge.
- [x] Keep the phone bridge alive: wake lock, automatic restart, Android settings hints.
- [x] Pick the Termux backup in a separate Restore backup menu.
- [x] Let the Custom theme edit each agent's full colour scheme.
### 3.0
- [x] Require approval for Deck pairing, use HTTPS with certificate pinning on the LAN, and harden bridge access.
- [x] Show subagent chats, selectable message text and collapsible tool and file lists.
### 3.1
  [x] Optimise vertical space when in landscape mode - put stuff in the same line, reduce padding. Keep
  [x] Make landscape mode keyboard be able to use the regular composer, inform that floating keyboard is preferred
  [x] Make quick shortcuts split into multiple lines in portrait mode (still scrolled in landscape)
  [x] Add preview mode to the editor, currently only for md (using the markdown.rs already present for agent text), make those files automatically previewable from the main screen.
  [x] Don't make term editor a seperate button in agents dir
  [x] Make vis/term switcher smaller
  [x] Add a customisable icon per agent color, the default should be the claude one used currently. Reuse the html icon as agy.
  [x] Add a file that informs the agents of all their capabilities and inform them in the system prompt
  [x] Make file pills (the ones given by the agent in a collapsable list) scrollable horizontally
### 3.2
  [x] Add micro commands for editor, with buttons (replace stays a command: Ctrl+E, `replace`)
  [x] Add a simple way to compile or run tests without invoking the agent (per project, modified automatically by the agent)
  [x] Add a way to link certain lines of code to the agent from the editor
  [x] Bring it back as an usable app for launching code files ("Open with Naron", and Linux programs run in the Shell tab; the app launcher built from this line by mistake was removed in 3.3.2+2)
  [x] Make short windows (split screen, small desktop windows) usable: one compact layout by height, a sidebar that scrolls as one list, a collapsible composer
  [x] Show images in chat (made by the agent or on the bridge's disk) and send images to agents that can see them
### 4.0
  [x] Add terminal composer syntax highlighting and completion
  [x] Try to set up tts if fine enough TTS can run locally, make it opt-in, same with STT. Add cool tts animation.
  [x] Carplay / whatever (purely audio and still visuals for road safety, also make it basic): drive mode and Android Auto, tried in Google's car simulator, not in a real car yet

### Unreleased

- [x] Refresh the effort selector.
