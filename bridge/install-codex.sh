#!/usr/bin/env bash
set -euo pipefail

export PATH="${PREFIX:-/usr}/bin:$HOME/.local/bin:$HOME/bin:$PATH"

IS_TERMUX=0
if [ -n "${TERMUX_VERSION:-}" ] || [[ "${PREFIX:-}" == *com.termux* ]]; then IS_TERMUX=1; fi

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"

# One setup at a time, a status file for Naron, a storage check (naron-setup-lib.sh). A bridge older
# than this script drops the library from an update: then the script simply runs without it.
. "$SCRIPT_DIR/naron-setup-lib.sh" 2>/dev/null || {
  for f in naron_begin naron_stage naron_step naron_need naron_done naron_pkg_repair; do eval "$f() { :; }"; done
  naron_fail() { echo "$2" >&2; exit 1; }; naron_run() { shift; "$@"; }
}
naron_begin agent:codex "Installing Codex" 600

setup_termux_bwrap() {
  [ "$IS_TERMUX" -eq 1 ] || return 0
  local true_bin="${PREFIX:-/data/data/com.termux/files/usr}/bin/true"
  local bin_dir="${NARON_HOME:-$HOME/.local/share/naron${NARON_INSTANCE:+-$NARON_INSTANCE}/launcher}/bin"
  local clean_path
  clean_path="$(printf '%s' "$PATH" | awk -v RS=: -v ORS=: -v rm="$bin_dir" '$0 != "" && $0 != rm' | sed 's/:$//')"

  if PATH="$clean_path" command -v bwrap >/dev/null 2>&1 \
     && PATH="$clean_path" bwrap --unshare-user --ro-bind / / -- "$true_bin" >/dev/null 2>&1; then
    echo "Native bubblewrap already works on this device."
    return 0
  fi

  local state_dir
  case "${XDG_STATE_HOME:-}" in
    /*) state_dir="$XDG_STATE_HOME/naron${NARON_INSTANCE:+-$NARON_INSTANCE}" ;;
    *) state_dir="$HOME/.local/state/naron${NARON_INSTANCE:+-$NARON_INSTANCE}" ;;
  esac
  local src_dir="$state_dir/bwrap-src"

  # Prefer bridge/bwrap alongside this script, or extract BUNDLED_BWRAP_SRC from server.mjs.
  if [ -d "$SCRIPT_DIR/bwrap" ] && [ -f "$SCRIPT_DIR/bwrap/main.c" ]; then
    src_dir="$SCRIPT_DIR/bwrap"
  elif [ -f "$SCRIPT_DIR/server.mjs" ] && command -v node >/dev/null 2>&1; then
    node - "$SCRIPT_DIR/server.mjs" "$src_dir" <<'NODE' || true
const fs = require('node:fs');
const path = require('node:path');
const [serverPath, outDir] = process.argv.slice(2);
const text = fs.readFileSync(serverPath, 'utf8');
// Gradle emits one JSON line. C struct definitions also contain "};".
const m = text.match(/^const BUNDLED_BWRAP_SRC = (\{.*\});$/m);
if (!m) process.exit(0);
const files = JSON.parse(m[1]);
fs.mkdirSync(outDir, { recursive: true });
for (const name of fs.readdirSync(outDir)) {
  if (/^[a-z0-9_-]+\.[ch]$/.test(name) && !Object.hasOwn(files, name)) {
    fs.unlinkSync(path.join(outDir, name));
  }
}
for (const [name, content] of Object.entries(files)) {
  if (/^[a-z0-9_-]+\.[ch]$/.test(name)) {
    fs.writeFileSync(path.join(outDir, name), content, 'utf8');
  }
}
NODE
  fi

  if [ ! -f "$src_dir/main.c" ]; then
    echo "Note: Termux bubblewrap sources not found yet; the bridge will build the helper on next start."
    return 0
  fi

  local cc=""
  for cand in clang gcc cc; do
    if command -v "$cand" >/dev/null 2>&1; then cc="$cand"; break; fi
  done
  if [ -z "$cc" ]; then
    echo "Installing clang to build Naron's Termux Bubblewrap sandbox helper..."
    pkg install -y clang || { echo "Warning: could not install clang; Codex restricted sandbox modes need clang."; return 0; }
    cc="clang"
  fi

  mkdir -p "$bin_dir"
  local tmp_bin="$bin_dir/.bwrap.tmp.$$"
  echo "Building Naron's Termux Bubblewrap sandbox helper..."
  if "$cc" -std=gnu11 -O2 -Wall -Wextra -pthread "$src_dir"/*.c -o "$tmp_bin"; then
    chmod 755 "$tmp_bin"
    mv -f "$tmp_bin" "$bin_dir/bwrap"
    if command -v node >/dev/null 2>&1; then
      node - "$src_dir" "$bin_dir/bwrap.hash" <<'NODE' || true
const fs = require('node:fs');
const path = require('node:path');
const crypto = require('node:crypto');
const [srcDir, hashFile] = process.argv.slice(2);
const h = crypto.createHash('sha256');
for (const name of fs.readdirSync(srcDir).sort()) {
  if (!/^[a-z0-9_-]+\.[ch]$/.test(name)) continue;
  h.update(name);
  h.update('\0');
  h.update(fs.readFileSync(path.join(srcDir, name), 'utf8').replace(/\r\n/g, '\n'));
  h.update('\0');
}
fs.writeFileSync(hashFile, `${h.digest('hex').slice(0, 16)}\n`, 'utf8');
NODE
    fi
    if "$bin_dir/bwrap" --ro-bind / / --dev /dev --unshare-net -- "$true_bin" >/dev/null 2>&1; then
      echo "Termux Bubblewrap sandbox helper is ready at $bin_dir/bwrap"
    else
      echo "Warning: built $bin_dir/bwrap, but the kernel rejected seccomp notifications."
    fi
  else
    rm -f "$tmp_bin"
    echo "Warning: could not compile Termux Bubblewrap helper."
  fi
}

if [ "${1:-}" = "--setup-bwrap" ]; then
  setup_termux_bwrap
  naron_done "The Codex sandbox helper is ready"
  exit 0
fi

# On Termux, a native Termux build (if the repo has one) beats the npm package.
if [ "$IS_TERMUX" -eq 1 ] && pkg show codex >/dev/null 2>&1; then
  echo "[1/4] Installing Codex from the Termux repository (native build)..."
  pkg install -y codex
else
  echo "[1/4] Installing OpenAI Codex CLI (@openai/codex)..."
  npm install -g @openai/codex

  # npm skips the per-platform binary package on Android: @openai/codex-linux-arm64 is
  # declared for os "linux" while Termux reports "android". The launcher supports Android
  # arm64 (it looks for the aarch64 musl build), so fetch that package where it expects it.
  if [ "$IS_TERMUX" -eq 1 ]; then
    ARCH="$(uname -m)"
    case "$ARCH" in
      aarch64|arm64) PLAT="linux-arm64"; TRIPLE="aarch64-unknown-linux-musl" ;;
      x86_64) PLAT="linux-x64"; TRIPLE="x86_64-unknown-linux-musl" ;;
      *) echo "Codex has no build for $ARCH."; exit 1 ;;
    esac
    ROOT="$(npm root -g)/@openai/codex"
    VER="$(node -p "require('$ROOT/package.json').version")"
    DEST="$ROOT/node_modules/@openai/codex-$PLAT"
    if [ ! -x "$DEST/vendor/$TRIPLE/bin/codex" ]; then
      echo "      Fetching the $PLAT binary (npm skips it on Android)..."
      TMP="$(mktemp -d)"
      (cd "$TMP" && npm pack "@openai/codex@${VER}-${PLAT}" >/dev/null)
      rm -rf "$DEST"
      mkdir -p "$DEST"
      tar -xzf "$TMP"/*.tgz -C "$DEST" --strip-components=1
      rm -rf "$TMP"
      chmod +x "$DEST/vendor/$TRIPLE/bin/"* 2>/dev/null || true
    fi
  fi
fi

echo "[2/4] Fixing shebang if on Termux..."
CODEX_BIN="$(command -v codex || true)"
if [ -n "$CODEX_BIN" ] && [ -f "$CODEX_BIN" ] && [ -n "${PREFIX:-}" ]; then
  if command -v termux-fix-shebang >/dev/null 2>&1; then
    termux-fix-shebang "$CODEX_BIN" || true
  else
    sed -i "1s|^#!/usr/bin/env |#!$PREFIX/bin/env |" "$CODEX_BIN" || true
  fi
fi

if [ "$IS_TERMUX" -eq 1 ]; then
  echo "[3/4] Setting up Termux Bubblewrap sandbox helper..."
  setup_termux_bwrap
else
  echo "[3/4] Skipping Termux Bubblewrap helper (not on Termux)."
fi

echo "[4/4] Verifying codex..."
if command -v codex >/dev/null 2>&1; then
  echo "Installed codex at: $(command -v codex)"
  if codex --version; then
    echo "Done! Sign in by opening the TUI tab (CLI: codex) or running 'codex login'."
    naron_done "Codex is installed"
  else
    echo ""
    echo "NOTE: 'codex' installed but failed to run on this device. Check the output above,"
    echo "or use Codex through a PC bridge."
    exit 1
  fi
else
  echo "Installer finished, but 'codex' was not found on PATH."
  exit 1
fi
