# Third-Party Open Source Notices

Naron (`naron`) is released under the MIT License (see `LICENSE`).
It bundles or depends on the following open-source libraries, all under MIT-compatible permissive licenses:

## Web UI (`web/package.json`)
- **React & React DOM** (`react`, `react-dom`) — MIT License — Copyright (c) Meta Platforms, Inc. and affiliates.
- **xterm.js & Fit Addon** (`@xterm/xterm`, `@xterm/addon-fit`) — MIT License — Copyright (c) The xterm.js authors.
- **Fontsource Inter, JetBrains Mono, Space Grotesk** (`@fontsource/*`) — SIL Open Font License 1.1 (fonts) / MIT License (packaging).
- **Vite, TypeScript, @vitejs/plugin-react** (build-time devDependencies) — MIT / Apache-2.0.

## micro editor engine (`micro-wasm/`, shipped as `web/public/micro/micro.wasm`)
- **micro** (`github.com/zyedidia/micro` v2.0.15: `pkg/highlight` and `runtime/syntax/*.yaml`) — MIT License — Copyright (c) 2016-2020 Zachary Yedidia, et al. Full text: `micro-wasm/UPSTREAM_MICRO_LICENSE.txt`.
- **go-yaml v2** (`gopkg.in/yaml.v2`) — Apache License 2.0 / MIT — Copyright (c) 2011-2016 Canonical Ltd.
- **Go runtime & `wasm_exec.js`** — BSD 3-Clause License — Copyright (c) 2009 The Go Authors.

## Bridge (`bridge/package.json`)
- **ws** (`ws`) — MIT License — Copyright (c) Einar Otto Stangvik.
- **node-forge** (`node-forge`) — used under the BSD 3-Clause License (offered as BSD-3-Clause OR GPL-2.0) — Copyright (c) Digital Bazaar, Inc. Generates the bridge's TLS certificate.

## Android Wrapper (`android/app/build.gradle.kts`)
- **AndroidX Core KTX, AppCompat, Media, WebKit, Games Activity** (`androidx.*`) — Apache License 2.0 — Copyright (c) The Android Open Source Project.

## Naron (`android-egui/Cargo.toml`)
- **egui / eframe** (`egui`, `eframe`) — MIT / Apache-2.0 License — Copyright (c) Emil Ernerfeldt.
- **winit / android-activity / jni / ndk-context** — MIT / Apache-2.0 License.
- **pulldown-cmark** — MIT License — CommonMark parsing.
- **fastframe-ui-diff** (`android-egui/src/editor/diff/`, adapted from `crates/fastframe-ui-diff` in github.com/crmne/fastframe) — MIT License — Copyright (c) 2026 Carmine Paolino. Line/word diff document, folding and diff row layout.
- **serie** (`core/naron-core/src/git_graph.rs`, adapted from `src/graph/calc.rs` in github.com/lusingander/serie) — MIT License — Copyright (c) 2024 Kyosuke Fujimoto. Git commit graph lane and merge-edge layout engine.
- **similar** (`similar`) — Apache License 2.0 — Copyright Armin Ronacher, Pierre-Étienne Meunier, Brandon Williams and contributors. Myers line and word diffing used by the editor's Diff mode.
- **syntect** — MIT License — syntax and theme assets for fenced code.
- **tokio / tokio-tungstenite** — MIT License — async runtime and WebSocket client.
- **rustls** (Apache-2.0 OR ISC OR MIT), **rustls-webpki** (ISC), **ring** (Apache-2.0 AND ISC) — TLS and certificate pinning.
- **webpki-roots** — CDLA-Permissive-2.0 — Mozilla's root certificates.
- **qrcode** — MIT / Apache-2.0 License — QR code matrix generation for pairing links.
- **vt100** — MIT License — VT100/ANSI terminal emulation for native Shell, TUI, and terminal editor tabs.
- **Noto Emoji** (`android-egui/assets/fonts/NotoEmoji.ttf`) — SIL Open Font License 1.1 — Copyright Google LLC. Full text: `android-egui/assets/fonts/NOTO_EMOJI_OFL.txt`.
- **resvg / usvg** — Apache-2.0 OR MIT License — Copyright (c) the resvg authors. Rasterises the web UI's SVG icons (`android-egui/src/icons.rs`).
- **image** (with **png**, **gif**, **image-webp**, **zune-jpeg**, **weezl**, **color_quant**) — MIT / Apache-2.0 License (zune-jpeg also Zlib) — Copyright (c) the image-rs developers. Decodes the images shown in chat.
- **tiny-skia** — BSD 3-Clause License — Copyright (c) 2011 Google Inc., 2020 Yevhenii Reizner. 2D rasteriser used by resvg.
- **Inter** (`android-egui/assets/fonts/Inter-Regular.ttf`, `Inter-SemiBold.ttf`, v4.1 from github.com/rsms/inter) — SIL Open Font License 1.1 — Copyright (c) 2016 The Inter Project Authors. Full text: `android-egui/assets/fonts/INTER_OFL.txt`. Also shipped as an APK asset for the native text fields.
- **Caveat** (`android-egui/assets/fonts/Caveat-Medium.ttf`, the 500 weight with Latin and Cyrillic only, from github.com/googlefonts/caveat) — SIL Open Font License 1.1 — Copyright 2014 The Caveat Project Authors. Full text: `android-egui/assets/fonts/CAVEAT_OFL.txt`.
- **OpenAI Codex** (the scenes, cards and counting rules of the Codex Recap in `android-egui/src/recap.rs`, `android-egui/src/recap/` and `bridge/recap.mjs`, adapted from `codex-rs/tui/src/recap` at tag rust-v0.179.0, github.com/openai/codex) — Apache License 2.0 — Copyright 2025 OpenAI. Changed: drawn at any size with soft edges and real type, stepped through by hand, counted by the bridge. Naron is not made or endorsed by OpenAI.
- **Space Grotesk** (`android-egui/assets/fonts/SpaceGrotesk-Medium.ttf`, `SpaceGrotesk-Bold.ttf`, v2.0.0 from github.com/floriankarsten/space-grotesk) — SIL Open Font License 1.1 — Copyright 2020 The Space Grotesk Project Authors. Full text: `android-egui/assets/fonts/SPACE_GROTESK_OFL.txt`.
- **JetBrains Mono** (`android-egui/assets/fonts/JetBrainsMono-Regular.ttf`, `JetBrainsMono-Bold.ttf`, v2.304 from github.com/JetBrains/JetBrainsMono) — SIL Open Font License 1.1 — Copyright 2020 The JetBrains Mono Project Authors. Full text: `android-egui/assets/fonts/JETBRAINS_MONO_OFL.txt`. Also shipped as an APK asset for the native text fields.
- **Nerd Fonts Symbols Only** (`android-egui/assets/fonts/SymbolsNerdFontMono-Regular.ttf`, v3.4.0 from github.com/ryanoasis/nerd-fonts) — MIT / SIL Open Font License 1.1 — Copyright (c) 2014 Ryan L McIntyre. Full text: `android-egui/assets/fonts/NERD_FONTS_LICENSE.txt`.
