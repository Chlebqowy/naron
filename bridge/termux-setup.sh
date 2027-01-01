#!/data/data/com.termux/files/usr/bin/bash
set -euo pipefail

# One setup at a time, a status file for Naron, a storage check and package repair. A copy of the
# bridge without the library (an update from an older bridge drops unknown files) still sets up.
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
# Naron Testing is a separate app: its own folders (naron-testing), ports and launcher, so it can be
# installed next to Naron and break nothing there. The app sets NARON_INSTANCE=testing; a copy run
# by hand is told by where it is.
case "$SCRIPT_DIR" in *naron-testing*) : "${NARON_INSTANCE:=testing}" ;; esac
export NARON_INSTANCE="${NARON_INSTANCE:-}"
NARON_NAME="Naron${NARON_INSTANCE:+ Testing}"
echo "=== $NARON_NAME: Termux setup ==="
[ -z "$NARON_INSTANCE" ] || echo "This installs the Naron Testing bridge, not Naron's. Naron's own bridge stays as it is."
if [ -n "$NARON_INSTANCE" ]; then LOCAL_PORT=8797; else LOCAL_PORT=8787; fi
if [ -f "$SCRIPT_DIR/naron-setup-lib.sh" ]; then
  . "$SCRIPT_DIR/naron-setup-lib.sh"
else
  # The launcher folder holds bridge/ (or bridge-bootstrap/, the first time).
  NARON_HOME="${NARON_HOME:-$(dirname "$SCRIPT_DIR")}"; export NARON_HOME
  naron_begin() { :; }; naron_stage() { :; }; naron_step() { :; }; naron_need() { :; }; naron_done() { :; }
  naron_fail() { echo "[naron] $2" >&2; exit 1; }; naron_pkg_repair() { :; }
  naron_run() { local m="$1"; shift; "$@" || naron_fail other "$m"; }
fi
naron_begin packages "Checking Termux" 0
naron_pkg_repair

APT_OPTS="-y -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold"
export DEBIAN_FRONTEND=noninteractive

# 0a. Shell: Claude Code refuses to start unless $SHELL is bash or zsh, and Termux sessions
#     started by another app (RUN_COMMAND) have none or Termux's `login`. Only this setup run
#     (it starts the installers) and the agent commands the bridge spawns (agentEnv in
#     server.mjs) get the override; the user's own shells keep their $SHELL.
case "${SHELL:-}" in */bash|*/zsh) [ -x "$SHELL" ] || export SHELL="$PREFIX/bin/bash" ;; *) export SHELL="$PREFIX/bin/bash" ;; esac
mkdir -p "$PREFIX/etc/profile.d"
cat > "$PREFIX/etc/profile.d/naron-env.sh" <<'ENVEOF'
# Written by Naron's termux-setup.sh
[ -n "${USER:-}" ] || export USER="$(id -un)"
ENVEOF
rm -f "$PREFIX/etc/profile.d/orbit-env.sh"

# 0b. Package mirror (all repos): pick one if none is chosen yet (Termux then tests and uses a working
#     mirror), and move old installs off retired hosts.
MIRRORS_DIR="$PREFIX/etc/termux/mirrors"
CHOSEN="$PREFIX/etc/termux/chosen_mirrors"
REPO_CHANGED=0
if [ -d "$MIRRORS_DIR" ] && [ ! -e "$CHOSEN" ]; then
  # A mirror group makes pkg test the mirrors and use a reachable one (like termux-change-repo
  # with "Mirror group: All"); the single default mirror is the fallback.
  for group in all default; do
    if [ -e "$MIRRORS_DIR/$group" ]; then
      ln -sf "$MIRRORS_DIR/$group" "$CHOSEN" && REPO_CHANGED=1 && echo "Mirror: Termux '$group' mirror group"
      break
    fi
  done
fi
SOURCES="$PREFIX/etc/apt/sources.list"
if [ -f "$SOURCES" ] && grep -Eq 'bintray\.com|termux\.net/|termux\.org/packages' "$SOURCES"; then
  echo "deb https://packages-cf.termux.dev/apt/termux-main stable main" > "$SOURCES"
  REPO_CHANGED=1
  echo "Mirror: replaced a retired package host with packages-cf.termux.dev"
fi

if [ "$REPO_CHANGED" -eq 1 ]; then
  pkg update $APT_OPTS || true
fi

# 0c. Shared storage (~/storage -> phone files): asks Android for the permission once. Only in
#     a visible session: background updates must never pop the dialog.
if [ ! -d "$HOME/storage" ] && [ -t 0 ] && command -v termux-setup-storage >/dev/null 2>&1; then
  echo "Allow Termux to access your files in the dialog (you can also deny)."
  termux-setup-storage || true
  sleep 2
fi

# 1. Install runtime dependencies only if missing
if ! command -v node >/dev/null 2>&1 || ! command -v python3 >/dev/null 2>&1 || ! command -v curl >/dev/null 2>&1; then
  # Node, Python and Git need about 700 MB.
  naron_need 700
  naron_step "Installing Node.js, Python and Git (a few minutes)"
  pkg update $APT_OPTS || true
  naron_run "Could not install the Termux packages." pkg install $APT_OPTS nodejs python git curl
fi

# A fresh Termux can ship a C++ runtime older than the one node was built against ("cannot locate
# symbol ... referenced by .../bin/node"). Upgrading the installed packages fixes that; it is done
# only when node does not start, so a working install is left alone.
if command -v node >/dev/null 2>&1 && ! node --version >/dev/null 2>&1; then
  naron_step "Updating Termux's packages so Node.js can start (a few minutes)"
  naron_pkg_repair || true
  naron_run "Could not update the Termux packages." pkg upgrade $APT_OPTS
  node --version >/dev/null 2>&1 || naron_fail dependency "Node.js does not start even after updating Termux's packages. Open Termux and run: pkg upgrade"
fi

# ripgrep: Claude Code's Glob/Grep tools need a system `rg` on Android (its bundled one is
# not built for Android; the bridge sets USE_BUILTIN_RIPGREP=0 on Termux)
if ! command -v rg >/dev/null 2>&1; then
  pkg install $APT_OPTS ripgrep || echo "Warning: could not install ripgrep; Claude's Glob/Grep tools won't work"
fi

# 2. Enable allow-external-apps so the Naron Android APK can auto-start the bridge
mkdir -p "$HOME/.termux"
PROPS="$HOME/.termux/termux.properties"
touch "$PROPS"
if grep -q '^allow-external-apps' "$PROPS"; then
  sed -i 's/^allow-external-apps.*/allow-external-apps = true/' "$PROPS"
else
  echo 'allow-external-apps = true' >> "$PROPS"
fi
termux-reload-settings || true

# 3. Install bridge files to $NARON_HOME/bridge
naron_stage bridge "Installing the $NARON_NAME bridge"
DEST="$NARON_HOME/bridge"
mkdir -p "$DEST"
for f in package.json server.mjs skills.mjs title.mjs config-host.mjs telemetry.mjs session-flow.mjs acrux-backend-termux.mjs images.mjs news.mjs recap.mjs read-only.mjs shell-tools.mjs forge.mjs bwrap.mjs tls-identity.mjs storage.mjs naron-setup-lib.sh pty-helper.py install-agy.sh install-claude.sh install-codex.sh install-kimi.sh termux-setup.sh bridge-version.txt; do
  if [ -f "$SCRIPT_DIR/$f" ] && [ "$SCRIPT_DIR/$f" != "$DEST/$f" ]; then
    cp "$SCRIPT_DIR/$f" "$DEST/$f"
  fi
done
# The Naron skills (the APK's server.mjs carries its own copy; this is for a copied bridge/ folder)
if [ -d "$SCRIPT_DIR/naron-skills" ] && [ "$SCRIPT_DIR" != "$DEST" ]; then
  rm -rf "$DEST/naron-skills"
  cp -r "$SCRIPT_DIR/naron-skills" "$DEST/naron-skills"
fi
# Termux seccomp-unotify Bubblewrap helper sources (server.mjs also carries a copy for APK updates)
if [ -d "$SCRIPT_DIR/bwrap" ] && [ "$SCRIPT_DIR" != "$DEST" ]; then
  rm -rf "$DEST/bwrap"
  cp -r "$SCRIPT_DIR/bwrap" "$DEST/bwrap"
fi
rm -f "$DEST/ORBIT_CAPABILITIES.md"
# A bridge older than a script drops it from the update it receives: never fail setup on that
for f in "$DEST"/*.sh; do chmod +x "$f"; done
# Reinstall dependencies whenever package.json changed (new optional deps arrive with updates)
PKG_SUM="$(md5sum "$DEST/package.json" 2>/dev/null | cut -d' ' -f1)"
if [ ! -d "$DEST/node_modules/ws" ] || [ "$PKG_SUM" != "$(cat "$DEST/.package.sum" 2>/dev/null)" ]; then
  naron_need 200
  naron_step "Installing the $NARON_NAME bridge's dependencies"
  naron_run "Could not install the bridge's dependencies." bash -c "cd '$DEST' && npm install --omit=dev"
  echo "$PKG_SUM" > "$DEST/.package.sum"
fi

# 4. Create the launcher script called by Android RUN_COMMAND intent & Termux:Boot
# Supports: --restart, --lan (HTTPS sharing), --local (stop sharing), --token <tok>, --port <p>
LAUNCHER="$NARON_HOME/start-bridge.sh"
# The instance is fixed here; everything else the launcher takes from where it lives.
{ printf '#!/data/data/com.termux/files/usr/bin/bash\nINSTANCE=%q\n' "$NARON_INSTANCE"; cat <<'EOF'
export PATH="$PREFIX/bin:$HOME/.local/bin:$PATH"
export DISABLE_AUTOUPDATER=1
# $SHELL is left alone here: the bridge sets bash for the agent commands it starts.
# This launcher keeps to its own folder, bridge and ports (Naron Testing has its own).
LEGACY="$(dirname "$(readlink -f "$0")")"
export NARON_INSTANCE="$INSTANCE" NARON_HOME="$LEGACY"
if [ -n "$INSTANCE" ]; then LOCAL_PORT=8797; LAN_PORT=8798; else LOCAL_PORT=8787; LAN_PORT=8788; fi
case "${XDG_STATE_HOME:-}" in
  /*) STATE="$XDG_STATE_HOME/naron${INSTANCE:+-$INSTANCE}" ;;
  *) STATE="$HOME/.local/state/naron${INSTANCE:+-$INSTANCE}" ;;
esac
PIDFILE="$LEGACY/bridge.pid"
LOGFILE="$STATE/bridge.log"
TOKENFILE="$STATE/lan.token"
ARGSFILE="$LEGACY/bridge.args"

RESTART=0
LAN=0
MODE_SPECIFIED=0
KEEP_ALIVE=0
PORT=""
TOKEN=""
LOCAL_TOKEN=""
while [ "$#" -gt 0 ]; do
  case "$1" in
    --restart) RESTART=1 ;;
    --lan) LAN=1; MODE_SPECIFIED=1; RESTART=1 ;;
    --local) LAN=0; MODE_SPECIFIED=1; RESTART=1 ;;
    --keep-alive) KEEP_ALIVE=1 ;;
    --port) shift; PORT="${1:-}" ;;
    --token) shift; TOKEN="${1:-}" ;;
    --local-token) shift; LOCAL_TOKEN="${1:-}" ;;
  esac
  shift || true
done

# Naron's token for this phone. Saved even when the bridge is already up: it reads the file.
if [ -n "$LOCAL_TOKEN" ]; then
  (umask 077; mkdir -p "$STATE" && printf '%s\n' "$LOCAL_TOKEN" > "$STATE/local.token") || exit 1
fi

# A managed restart keeps the previous sharing mode. Migrate the former LAN port
# because $LOCAL_PORT now belongs to the same-device HTTP listener.
if [ "$RESTART" -eq 1 ] && [ "$MODE_SPECIFIED" -eq 0 ] && [ -f "$ARGSFILE" ]; then
  mapfile -t previous < "$ARGSFILE"
  for ((i = 0; i < ${#previous[@]}; i++)); do
    case "${previous[i]}" in
      --lan) LAN=1 ;;
      --port) [ -n "$PORT" ] || PORT="${previous[i+1]:-}"; i=$((i + 1)) ;;
      --token) [ -n "$TOKEN" ] || TOKEN="${previous[i+1]:-}"; i=$((i + 1)) ;;
    esac
  done
  if [ "$LAN" -eq 1 ] && [ "$PORT" = "$LOCAL_PORT" ]; then PORT=$LAN_PORT; fi
fi

if [ "$LAN" -eq 1 ]; then
  PORT="${PORT:-$LAN_PORT}"
  if [ "$PORT" = "$LOCAL_PORT" ]; then
    echo "Port $LOCAL_PORT is reserved for this phone. Use port $LAN_PORT for LAN sharing." >&2
    exit 1
  fi
else
  PORT="${PORT:-$LOCAL_PORT}"
fi

# Without a wake lock Android suspends the bridge and its agents once the screen is off.
termux-wake-lock >/dev/null 2>&1 || true

bridge_alive() {
  local pid
  [ -s "$PIDFILE" ] && read -r pid < "$PIDFILE" || return 1
  [[ "$pid" =~ ^[1-9][0-9]*$ ]] && kill -0 "$pid" 2>/dev/null &&
    [ "/proc/$pid/cwd" -ef "$LEGACY/bridge" ]
}

# Starts node with the saved arguments. Call with the start lock (fd 8) held; node must not inherit
# either lock.
start_node() {
  local args
  mapfile -t args < "$ARGSFILE"
  cd "$LEGACY/bridge" || return 1
  nohup node server.mjs "${args[@]}" >> "$LOGFILE" 2>&1 8>&- 9>&- &
  echo $! > "$PIDFILE"
}

# Keep Termux's command service active while its detached bridge is running, and start the bridge
# again if Android kills it. A gap of one check is left for restarts, and setup is never raced.
# After five short runs retry once a minute. Five healthy minutes restore the fast retry.
keep_termux_service() {
  [ "$KEEP_ALIVE" -eq 1 ] || return 0
  exec 9>"$LEGACY/bridge-service.lock"
  flock -n 9 || return 0
  local misses=0 healthy=0 revived=0 threshold
  while true; do
    if bridge_alive; then
      misses=0
      healthy=$((healthy + 1))
      if [ "$healthy" -ge 60 ]; then revived=0; fi
    elif ! pgrep -f 'termux-setup\.sh' >/dev/null 2>&1; then
      healthy=0
      misses=$((misses + 1))
      threshold=2
      if [ "$revived" -ge 5 ]; then threshold=12; fi
      if [ "$misses" -ge "$threshold" ] && flock -w 10 8; then
        if ! bridge_alive && ! pgrep -f 'termux-setup\.sh' >/dev/null 2>&1; then
          revived=$((revived + 1))
          echo "[naron] $(date '+%F %T') the bridge stopped; starting it again" >> "$LOGFILE"
          start_node
        fi
        flock -u 8
        misses=0
      fi
    fi
    sleep 5 8>&- 9>&-
  done
}

# One start at a time: the app and the loop above may both notice a dead bridge.
exec 8>"$LEGACY/bridge-start.lock"
flock -w 10 8

if [ "$RESTART" -eq 1 ]; then
  if bridge_alive; then
    kill "$(cat "$PIDFILE")" 2>/dev/null || true
  fi
  # Only this app's bridge: Naron and Naron Testing both run `node server.mjs`.
  for pid in $(pgrep -f "node server.mjs" 2>/dev/null); do
    [ "/proc/$pid/cwd" -ef "$LEGACY/bridge" ] && kill "$pid" 2>/dev/null
  done
  true
  sleep 1 8>&-
elif bridge_alive; then
  flock -u 8
  keep_termux_service
  exit 0
fi

# Move launcher-owned data after stopping any older process that writes it.
(umask 077; mkdir -p "$STATE") || exit 1
for name in lan.token bridge.log bridge.log.old; do
  [ -e "$LEGACY/$name" ] || continue
  target="$STATE/$name"
  if [ -e "$target" ]; then
    backup="$(mktemp -d "$STATE/legacy-backup-XXXXXXXX")" || exit 1
    target="$backup/$name"
  fi
  mv -- "$LEGACY/$name" "$target" || exit 1
done

if [ "$LAN" -eq 1 ]; then
  if [ -z "${TOKEN//[[:space:]]/}" ] && [ -f "$TOKENFILE" ]; then
    TOKEN="$(cat "$TOKENFILE")"
  fi
  if [ -z "${TOKEN//[[:space:]]/}" ]; then
    TOKEN="$(node -e "process.stdout.write(require('crypto').randomBytes(32).toString('hex'))")" || exit 1
    [ -n "$TOKEN" ] || exit 1
    (umask 077; printf '%s\n' "$TOKEN" > "$TOKENFILE") || exit 1
    chmod 600 "$TOKENFILE" || exit 1
  fi
  echo "Starting the Naron${INSTANCE:+ Testing} bridge on HTTPS port $PORT"
  ARGS=(--lan --port "$PORT" --token "$TOKEN")
else
  ARGS=(--host 127.0.0.1 --port "$PORT")
fi
(umask 077; printf '%s\n' "${ARGS[@]}" > "$ARGSFILE")
# The previous run's log is what shows why it stopped.
if [ -f "$LOGFILE" ]; then mv -f "$LOGFILE" "$LOGFILE.old"; fi
start_node
flock -u 8
keep_termux_service
EOF
} > "$LAUNCHER"
chmod +x "$LAUNCHER"
# A fixed name for the launcher, wherever the folder is: `naron-start-bridge --restart`.
ln -sf "$LAUNCHER" "$PREFIX/bin/naron${NARON_INSTANCE:+-$NARON_INSTANCE}-start-bridge"

# `naron-edit <file>` in the Termux app: bring Naron up with the file in its editor.
# (Naron's own Shell tab defines a function of the same name that needs no app launch.)
EDIT_BIN="$PREFIX/bin/naron${NARON_INSTANCE:+-$NARON_INSTANCE}-edit"
cat > "$EDIT_BIN" <<'EOF'
#!/data/data/com.termux/files/usr/bin/bash
if [ "$#" -ne 1 ] || [ -z "$1" ]; then
  echo 'usage: naron-edit <file>' >&2
  exit 2
fi
file=$1
[[ $file == /* ]] || file=${PWD%/}/$file
if [ ! -f "$file" ]; then
  printf 'naron-edit: not a file: %q\n' "$1" >&2
  exit 1
fi
out=$(am start --user 0 -n io.github.chlebqowy.naron/io.github.chlebqowy.naron.EguiActivity \
  -a io.github.chlebqowy.naron.EDIT --es path "$file" 2>&1)
status=$?
if [ "$status" -ne 0 ] || [[ $out == *Error* ]]; then
  printf 'naron-edit: could not open Naron\n%s\n' "$out" >&2
  exit 1
fi
EOF
# Naron Testing's command opens Naron Testing, not Naron.
[ -z "$NARON_INSTANCE" ] || sed -i 's|io\.github\.chlebqowy\.naron/|io.github.chlebqowy.naron.test/|' "$EDIT_BIN"
chmod +x "$EDIT_BIN"
rm -f "$PREFIX/bin/orbit-edit"

# 5. Optional Termux:Boot auto-start
# (Naron Testing does not start with the phone.)
if [ -z "$NARON_INSTANCE" ]; then
  mkdir -p "$HOME/.termux/boot"
  ln -sf "$LAUNCHER" "$HOME/.termux/boot/naron-bridge.sh"
  rm -f "$HOME/.termux/boot/agy-pocket-bridge.sh"
fi

# 6. Keep an existing Termux Claude Code install from auto-updating into a build that can't run here
if command -v claude >/dev/null 2>&1; then
  bash "$DEST/install-claude.sh" --harden || true
fi

# 6b. Build Naron's Termux Bubblewrap helper for Codex if Codex is installed
if command -v codex >/dev/null 2>&1; then
  bash "$DEST/install-codex.sh" --setup-bwrap || true
fi

# 7. Check if `agy` is installed
if ! command -v agy >/dev/null 2>&1; then
  echo ""
  echo "NOTE: 'agy' was not found on PATH yet."
  echo "To install Google's Antigravity CLI, run:"
  echo "  bash $NARON_HOME/bridge/install-agy.sh"
  echo "Then authenticate with: agy acp --login"
else
  echo "Found agy at: $(command -v agy)"
fi

echo ""
echo "Starting the $NARON_NAME bridge..."
"$LAUNCHER" --restart 7>&-
for _ in {1..10}; do
  if curl -fs --max-time 1 "http://127.0.0.1:$LOCAL_PORT/health"; then
    echo ""
    echo "Setup complete!"
    echo ""
    naron_done "The $NARON_NAME bridge is running"
    echo "Optional, if the bridge stops while the phone is locked:"
    echo "  - set Termux's battery usage to Unrestricted and allow its background activity"
    echo "  - Android 14+: turn on 'Disable child process restrictions' in Developer options"
    echo "  (this uses more battery)"
    exit 0
  fi
  sleep 1
done
case "${XDG_STATE_HOME:-}" in
  /*) STATE="$XDG_STATE_HOME/naron${NARON_INSTANCE:+-$NARON_INSTANCE}" ;;
  *) STATE="$HOME/.local/state/naron${NARON_INSTANCE:+-$NARON_INSTANCE}" ;;
esac
echo "The $NARON_NAME bridge did not become ready. Recent output from $STATE/bridge.log:" >&2
tail -n 20 "$STATE/bridge.log" >&2
naron_fail other "The $NARON_NAME bridge did not start. See $STATE/bridge.log in Termux."
