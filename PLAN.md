Add [x] to each part of the plan when completed.

# Naron TODOs

## 2.2

- [x] Document the native visual style in AESTHETIC.md.
- [x] Stabilize the workspace picker animation and its Change label.
- [x] Preserve the original Termux backup and let users choose the pre-reapply snapshot.
- [x] Highlight the open file in Files and share styling across Files, Editor, and Shell.
- [x] Address the native source TODOs for file actions, terminal input, prompt effects, and editor chrome.
- [x] Let the Shell pill switch to the selected agent TUI and add independent Shell tabs.
- [x] Preserve composer typography during overlays, including Android Bold text.
- [x] Verified the native APK on the Nothing test phone and prepared the ARM64 and x86_64 build for upload.

## 2.2.1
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
## 2.3
- [x] Open files from the Files tab in the device's default app.
- [x] Queue messages during a turn and list files changed by shell commands.
- [x] Add a terminal scrollback badge that returns to the prompt, and fix the clipped composer edge.
- [x] Keep the phone bridge alive: wake lock, automatic restart, Android settings hints.
- [x] Pick the Termux backup in a separate Restore backup menu.
- [x] Let the Custom theme edit each agent's full colour scheme.

## 3.0
- [x] Require approval for Deck pairing, use HTTPS with certificate pinning on the LAN, and harden bridge access.
- [x] Show subagent chats, selectable message text and collapsible tool and file lists.

## 3.1
  [x] Optimise vertical space when in landscape mode - put stuff in the same line, reduce padding. Keep
  [x] Make landscape mode keyboard be able to use the regular composer, inform that floating keyboard is preferred
  [x] Make quick shortcuts split into multiple lines in portrait mode (still scrolled in landscape)
  [x] Add preview mode to the editor, currently only for md (using the markdown.rs already present for agent text), maybe .svg in the future, make those files automatically previewable from the main screen.
  [x] Don't make term editor a seperate button in agents dir
  [x] Make vis/term switcher smaller
  [x] Add a customisable icon per agent color, the default should be the claude one used currently. Reuse the html icon as agy.
  [x] Add a file that informs the agents of all their capabilities and inform them in the system prompt
  [x] Make file pills (the ones given by the agent in a collapsable list) scrollable horizontally
 	  Implement keyboard shortcuts from the PC app
 	  Add more parity with PC app
## 3.2
  - [ ] Colour files in the file manager using terminal LS_COLORS values.
  Add usage limit info
  Add arrows and modifier keys (ctrl, shift and alt) to the terminal composer
  [x] Add micro commands for editor, with buttons (replace stays a command: Ctrl+E, `replace`)
  Improve animations, particularly fading ones
  [x] Add a simple way to compile or run tests without invoking the agent (per project, modified automatically by the agent)
  [x] Add a way to link certain lines of code to the agent from the editor
  [x] Bring it back as an usable app for launching code files ("Open with Naron", and Linux programs run in the Shell tab; the app launcher built from this line by mistake was removed in 3.3.2+2)
  [x] Make short windows (split screen, small desktop windows) usable: one compact layout by height, a sidebar that scrolls as one list, a collapsible composer
  [x] Show images in chat (made by the agent or on the bridge's disk) and send images to agents that can see them
  Add image gen support (maybe premium in the future): Codex's own images already show in Naron and Acrux
## 4.0 
  Premium maybe (plans in phone notes, make it a propietary extention for the open-source base)
  Add agent pipelines, gate that behind premium if it's legal (might be a bit weird legally as it doesn't move user -> agent)
  [x] Add terminal composer syntax highlighting and completion
  [x] Try to set up tts if fine enough TTS can run locally, make it opt-in, same with STT. Add cool tts animation. 
  [x] Carplay / whatever (purely audio and still visuals for road safety, also make it basic): drive mode and Android Auto, tried in Google's car simulator, not in a real car yet
  Maybe iOS port but only with APIs and PC
  Cloud hosting maybe      
  Add a way to spawn subagent types as main      
  Play store version w/ custom dir, bundled coreutils and git and some other nice terminal utilities
  Way to run python and c on play store, few bundled libs including textual and ncurses but also some other nice libs like nlohmann json
  Custom small API for rendering stuff to be compiled into wasm and ran in the browser
  Describe the API and make it consistent with the rest so the aesthetic stays the same
  Make agents aware of how to use it

## 4.1
  Maybe add a manual-centric mode where the app is oriented around actual coding and the agent is secondary
