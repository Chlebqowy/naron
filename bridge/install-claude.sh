#!/data/data/com.termux/files/usr/bin/bash
set -euo pipefail

export PATH="$PREFIX/bin:$HOME/.local/bin:$HOME/bin:$PATH"
export DISABLE_AUTOUPDATER=1
export DEBIAN_FRONTEND=noninteractive

# One setup at a time, a status file for Naron, a storage check (naron-setup-lib.sh). A bridge older
# than this script drops the library from an update: then the script simply runs without it.
. "$(dirname "$0")/naron-setup-lib.sh" 2>/dev/null || {
  for f in naron_begin naron_stage naron_step naron_need naron_done naron_pkg_repair; do eval "$f() { :; }"; done
  naron_fail() { echo "$2" >&2; exit 1; }; naron_run() { shift; "$@"; }
}
# `--glibc`: only what regular Linux programs need (the Shell tab's `naron-run`).
if [ "${1:-}" = "--glibc" ]; then
  naron_begin glibc "Installing the Linux libraries" 300
else
  naron_begin agent:claude "Installing Claude Code" 1000
fi

# Claude Code on Termux.
# Since 2.1.113 @anthropic-ai/claude-code ships only native binaries (no android build). The
# Linux glibc builds (arm64 and x64) need a glibc loader at the standard path their ELF header
# names (/lib/ld-linux-aarch64.so.1, /lib64/ld-linux-x86-64.so.2), which Android doesn't have.
# Anthropic's terms say the Claude Code binary must not be modified and must run as published,
# so Naron never patches it: proot binds Termux's glibc loader (glibc-repo, the same loader
# Naron installs for agy) to that path, and the unmodified binary runs as shipped. (A Bun
# binary can't be started through ld.so instead: it finds its embedded code via
# /proc/self/exe.) proot also emulates syscalls Android's app seccomp filter blocks on x86_64
# (`access` -> "Bad system call"). LD_PRELOAD (termux-exec, a bionic library) must not reach
# the glibc loader.
# Checked 2026-11-27 on Android 15: arm64 phone (2.1.326 runs Opus 5.5) and x86_64 emulator
# (2.1.326 starts, API reachable). 2026-11-30: 2.1.332 (npm `latest`) on the x86_64 emulator,
# through the bridge: stream-json turns, Bash, and its built-in find/grep (the binary re-run as
# bfs/ugrep). If the native build fails (other arch, too little space, it doesn't start),
# install the last pure-JS build (2.1.112), which can't use models that need >= 2.1.280
# (e.g. Opus 5.5).
CLAUDE_CHANNEL="${CLAUDE_CODE_TERMUX_VERSION:-latest}"   # npm dist-tag or exact version
JS_FALLBACK_VERSION="2.1.112"
NATIVE_DIR="$PREFIX/lib/naron-claude"
case "$(uname -m)" in
  aarch64) NATIVE_PKG="@anthropic-ai/claude-code-linux-arm64"; LOADER_PATH="/lib/ld-linux-aarch64.so.1" ;;
  x86_64) NATIVE_PKG="@anthropic-ai/claude-code-linux-x64"; LOADER_PATH="/lib64/ld-linux-x86-64.so.2" ;;
  *) NATIVE_PKG=""; LOADER_PATH="" ;;
esac
GLIBC_LOADER="${LOADER_PATH:+$PREFIX/glibc/lib/${LOADER_PATH##*/}}"
APT_OPTS="-y -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold"
TMP_DIR="${PREFIX}/tmp"

# Keep the installed build from replacing itself (with Claude Code's own setting): its updater
# installs a build that Termux can only start through Naron's proot wrapper. Termux sessions
# are login shells that read $PREFIX/etc/profile.d and ~/.profile but not ~/.bashrc, so set the
# switch in all of them plus Claude's own config. Updates go through this script (Naron's
# Update button runs it again).
harden_claude() {
  mkdir -p "$PREFIX/etc/profile.d"
  {
    echo '# Added by Naron: Claude Code is updated by Naron, not by itself'
    echo 'export DISABLE_AUTOUPDATER=1'
  } > "$PREFIX/etc/profile.d/naron-claude.sh"
  rm -f "$PREFIX/etc/profile.d/orbit-claude.sh"
  for rc in "$HOME/.bashrc" "$HOME/.profile"; do
    touch "$rc"
    grep -q 'DISABLE_AUTOUPDATER=1' "$rc" || echo 'export DISABLE_AUTOUPDATER=1' >> "$rc"
  done
  node -e '
    const fs = require("fs"), p = require("path").join(require("os").homedir(), ".claude.json");
    let c = {};
    try { c = JSON.parse(fs.readFileSync(p, "utf8")); } catch {}
    if (c.autoUpdates !== false) {
      c.autoUpdates = false;
      fs.writeFileSync(p, JSON.stringify(c, null, 2));
    }
  ' || true
}

# The pure-JS build looks for system ripgrep only on Windows; elsewhere it always runs
# vendor/ripgrep/<arch>-<platform>/rg, which has no android build (Glob/Grep then fail with
# "spawn .../x64-android/rg ENOENT"). Point that path at Termux's rg.
link_js_ripgrep() {
  local pkg="$PREFIX/lib/node_modules/@anthropic-ai/claude-code"
  [ -f "$pkg/cli.js" ] || return 0
  command -v rg >/dev/null 2>&1 || apt-get install $APT_OPTS ripgrep || return 0
  local dir="$pkg/vendor/ripgrep/$(node -p process.arch)-android"
  chmod u+w "$pkg" "$pkg/vendor" "$pkg/vendor/ripgrep" 2>/dev/null || true
  mkdir -p "$dir" && ln -sf "$(command -v rg)" "$dir/rg"
}

if [ "${1:-}" = "--harden" ]; then
  harden_claude
  link_js_ripgrep || true
  exit 0
fi

# proot needs its loader ($PREFIX/libexec/proot/loader). Some mirrors (seen: termux.net with
# proot 5.1.107.80) ship a package without it, and then every proot run fails with ENOENT. In that
# case install the current proot from the main Termux repository, checked against its SHA-256.
ensure_proot() {
  command -v proot >/dev/null 2>&1 || apt-get install $APT_OPTS proot || true
  [ -x "$PREFIX/libexec/proot/loader" ] && return 0
  echo "This mirror's proot has no loader; installing proot from packages.termux.dev..."
  local base="https://packages.termux.dev/apt/termux-main" entry file sum deb
  entry="$(curl -fsSL "$base/dists/stable/main/binary-$(dpkg --print-architecture)/Packages" |
    awk '/^Package: proot$/ {f=1} f && /^(Filename|SHA256):/ {print $2} f && /^$/ {f=0}')" || return 1
  file="$(printf '%s\n' "$entry" | sed -n 1p)"
  sum="$(printf '%s\n' "$entry" | sed -n 2p)"
  [ -n "$file" ] && [ -n "$sum" ] || return 1
  deb="$TMP_DIR/naron-proot.deb"
  curl -fsSL "$base/$file" -o "$deb" || { rm -f "$deb"; return 1; }
  if ! printf '%s  %s\n' "$sum" "$deb" | sha256sum -c --status; then
    echo "proot download failed its checksum."
    rm -f "$deb"
    return 1
  fi
  dpkg -i "$deb" || apt-get install -f $APT_OPTS || true
  rm -f "$deb"
  [ -x "$PREFIX/libexec/proot/loader" ]
}

ensure_glibc() {
  if [ -n "$GLIBC_LOADER" ] && [ -e "$GLIBC_LOADER" ]; then
    return 0
  fi
  echo "Installing Termux glibc (glibc-repo)..."
  if ! apt-get install $APT_OPTS glibc-repo; then
    GLIBC_REPO_DEB="$TMP_DIR/glibc-repo_1.0_all.deb"
    curl -fsSL "https://packages.termux.dev/apt/termux-main/pool/main/g/glibc-repo/glibc-repo_1.0_all.deb" -o "$GLIBC_REPO_DEB"
    dpkg -i "$GLIBC_REPO_DEB" || apt-get install -f $APT_OPTS || true
    rm -f "$GLIBC_REPO_DEB"
  fi
  if [ -f "$PREFIX/etc/apt/sources.list.d/glibc.list" ]; then
    sed -i 's|https\?://[^ ]*/apt/termux-glibc|https://packages.termux.dev/apt/termux-glibc|g' "$PREFIX/etc/apt/sources.list.d/glibc.list" || true
  else
    mkdir -p "$PREFIX/etc/apt/sources.list.d"
    echo "deb https://packages.termux.dev/apt/termux-glibc glibc stable" > "$PREFIX/etc/apt/sources.list.d/glibc.list"
  fi
  apt-get update -y
  apt-get install $APT_OPTS glibc
  [ -e "$GLIBC_LOADER" ]
}

if [ "${1:-}" = "--glibc" ]; then
  ensure_glibc || naron_fail glibc "Couldn't install Termux glibc"
  ensure_proot || naron_fail glibc "Couldn't install a working proot"
  # C++ and Rust programs also want libstdc++ and libgcc_s.
  [ -e "$PREFIX/glibc/lib/libgcc_s.so.1" ] || apt-get install $APT_OPTS gcc-libs-glibc ||
    echo "Warning: couldn't install gcc-libs-glibc; C++ and Rust programs may not start"
  naron_done "The Linux libraries are installed"
  exit 0
fi

remove_js_install() {
  if [ -d "$PREFIX/lib/node_modules/@anthropic-ai/claude-code" ]; then
    chmod -R u+w "$PREFIX/lib/node_modules/@anthropic-ai/claude-code" 2>/dev/null || true
  fi
  npm uninstall -g @anthropic-ai/claude-code >/dev/null 2>&1 || true
}

# Native build: download, check that the unmodified binary starts, install a `claude` wrapper.
install_native() {
  [ -n "$NATIVE_PKG" ] || { echo "No native build for $(uname -m)."; return 1; }
  local free_kb
  free_kb="$(df -Pk "$PREFIX" | awk 'NR==2 {print $4}')"
  if [ "${free_kb:-0}" -lt 900000 ]; then
    echo "Less than ~900 MB free: skipping the native build (it needs ~400 MB)."
    return 1
  fi
  ensure_glibc || { echo "Couldn't install Termux glibc."; return 1; }
  ensure_proot || { echo "Couldn't install a working proot."; return 1; }
  # How the unmodified binary is started (see the top of this file).
  local runner="env -u LD_PRELOAD $PREFIX/bin/proot -b $GLIBC_LOADER:$LOADER_PATH "

  local work
  work="$(mktemp -d "$TMP_DIR/naron-claude.XXXXXX")"
  (
    cd "$work"
    npm pack --silent "${NATIVE_PKG}@${CLAUDE_CHANNEL}" >/dev/null
    tar xzf ./*.tgz
  ) || { rm -rf "$work"; return 1; }
  local version
  version="$(node -p "require('$work/package/package.json').version")"
  local dest="$NATIVE_DIR/$version"
  rm -rf "$dest"
  mkdir -p "$dest"
  mv "$work/package/claude" "$dest/claude"
  rm -rf "$work"
  chmod 700 "$dest/claude"
  if ! DISABLE_AUTOUPDATER=1 $runner"$dest/claude" --version >/dev/null 2>&1; then
    echo "The native build doesn't start on this device."
    rm -rf "$dest"
    return 1
  fi

  remove_js_install
  cat > "$PREFIX/bin/claude" <<EOF
#!$PREFIX/bin/sh
# Installed by Naron (bridge/install-claude.sh): Claude Code $version, native ${NATIVE_PKG#*code-} build
# run unmodified on Termux's glibc through proot. Updated by Naron; the self-updater stays off.
export DISABLE_AUTOUPDATER=1
# The bundled ripgrep is a glibc binary Claude can't start here; use Termux's.
export USE_BUILTIN_RIPGREP=0
# Claude needs \$SHELL to be bash or zsh; Termux sessions opened by other apps report \`login\`.
case "\${SHELL:-}" in */bash|*/zsh) ;; *) export SHELL="$PREFIX/bin/bash" ;; esac
exec ${runner}"$dest/claude" "\$@"
EOF
  chmod 755 "$PREFIX/bin/claude"
  # keep only this version
  for d in "$NATIVE_DIR"/*; do
    [ "$d" = "$dest" ] || rm -rf "$d"
  done
  echo "Installed native Claude Code $version."
}

install_js() {
  echo "Installing the pure-JS Claude Code ${JS_FALLBACK_VERSION} instead..."
  rm -f "$PREFIX/bin/claude"
  rm -rf "$NATIVE_DIR"
  remove_js_install
  DISABLE_AUTOUPDATER=1 npm install -g "@anthropic-ai/claude-code@${JS_FALLBACK_VERSION}"
  # Start cli.js through node from a wrapper instead of fixing its `#!/usr/bin/env` line:
  # Naron leaves Anthropic's files as published.
  local cli="$PREFIX/lib/node_modules/@anthropic-ai/claude-code/cli.js"
  [ -f "$cli" ] || return 1
  rm -f "$PREFIX/bin/claude"
  cat > "$PREFIX/bin/claude" <<EOF
#!$PREFIX/bin/sh
# Installed by Naron (bridge/install-claude.sh): Claude Code ${JS_FALLBACK_VERSION} (pure JS).
export DISABLE_AUTOUPDATER=1
export USE_BUILTIN_RIPGREP=0
case "\${SHELL:-}" in */bash|*/zsh) ;; *) export SHELL="$PREFIX/bin/bash" ;; esac
exec "$PREFIX/bin/node" "$cli" "\$@"
EOF
  chmod 755 "$PREFIX/bin/claude"
  link_js_ripgrep || echo "Warning: couldn't link ripgrep; Claude's Glob/Grep tools won't work"
}

echo "[1/3] Installing Claude Code (${CLAUDE_CHANNEL}, native build)..."
if ! install_native; then
  install_js
fi

echo "[2/3] Turning off Claude Code's self-updater (Naron updates it)..."
harden_claude

echo "[3/3] Verifying claude..."
if command -v claude >/dev/null 2>&1; then
  echo "Done! Installed claude at: $(command -v claude)"
  DISABLE_AUTOUPDATER=1 claude --version
  echo "Next: open the TUI tab (with CLI: claude) or Termux and run 'claude' once to sign in."
  naron_done "Claude Code is installed"
else
  echo "Installer finished, but 'claude' was not found on PATH."
  exit 1
fi
