#!/data/data/com.termux/files/usr/bin/bash
# Shared by termux-setup.sh and install-*.sh (sourced, never run): one setup at a time, a status
# file Naron can read, a storage check, and repair of a package install that was cut short.
#
#   naron_begin <stage> <message> [need-MB]   take the lock, check storage, report "running"
#   naron_stage <stage> "<message>"           the next part of the same setup
#   naron_need <MB>                           stop with a clear reason if less is free
#   naron_step "<message>"                    a new line of progress for the same stage
#   naron_run "<failure>" <cmd...>             run, show the output, and classify a failure
#   naron_fail <error> "<message>"            report "failed" and exit (error: network, storage,
#                                             dependency, other; a second setup exits 75 and
#                                             leaves the file alone)
#   naron_done "<message>"                    report "done"
#   naron_pkg_repair                          finish or undo a dpkg/apt run that was interrupted
#
# The status file is setup-status.json in the launcher folder ($NARON_HOME), written atomically (Naron reads it through Termux
# and the bridge serves it as `setup:status`); the output of the run is kept in setup.log beside it. Fields: v, stage, state (running|done|failed), error, message, pid, updated.
# A "running" file whose pid is gone means the setup was interrupted (the bridge reports that).

# Naron's launcher folder (start-bridge.sh, bridge/, the status file, locks). A new install lives in
# the XDG data folder, ~/.local/share/naron/launcher; one that already has its launcher in the older
# ~/.naron stays there. The folder is never mixed: the first of these that holds start-bridge.sh is
# the one, and the app exports the answer as NARON_HOME so every script, the launcher and the bridge
# agree. Naron Testing is a separate app (NARON_INSTANCE=testing, set by the app) with its own
# folders (naron-testing, ~/.naron-testing) and ports. Keep in step with `env` in Termux.kt and
# `launcherDir` in storage.mjs.
naron_resolve_home() {
  local n="naron${NARON_INSTANCE:+-$NARON_INSTANCE}" x="" d
  case "${XDG_DATA_HOME:-}" in /*) x="$XDG_DATA_HOME/$n/launcher" ;; esac
  for d in "$x" "$HOME/.local/share/$n/launcher" "$HOME/.$n"; do
    if [ -n "$d" ] && [ -f "$d/start-bridge.sh" ]; then printf '%s' "$d"; return; fi
  done
  printf '%s' "${x:-$HOME/.local/share/$n/launcher}"
}
NARON_HOME="${NARON_HOME:-$(naron_resolve_home)}"
export NARON_HOME
NARON_STATUS="${NARON_HOME}/setup-status.json"
NARON_LOCK="${NARON_HOME}/setup.lock"
NARON_LOG="${NARON_HOME}/setup.log"
_naron_stage=""
# A script started by another one that holds the lock (termux-setup.sh runs the installers'
# repair steps) is part of that setup: it reports nothing of its own.
_naron_nested="${NARON_SETUP_LOCKED:+1}"

_naron_json() { # escape for a JSON string: backslash, quote, control characters
  printf '%s' "$1" | tr '\n\r\t' '   ' | sed -e 's/\\/\\\\/g' -e 's/"/\\"/g' | cut -c1-300
}

naron_status() { # <stage> <state> <error> <message>
  [ -z "$_naron_nested" ] || return 0
  mkdir -p "$NARON_HOME" 2>/dev/null || return 0
  local tmp="${NARON_STATUS}.$$"
  printf '{"v":1,"stage":"%s","state":"%s","error":"%s","message":"%s","pid":%s,"updated":%s}\n' \
    "$(_naron_json "$1")" "$2" "$(_naron_json "$3")" "$(_naron_json "$4")" "$$" "$(date +%s)" > "$tmp" \
    && mv -f "$tmp" "$NARON_STATUS"
}

naron_step() { # <message>
  echo "[naron] $1"
  naron_status "$_naron_stage" running "" "$1"
}

naron_release() { # let go of the lock: nothing started from here on may keep it
  flock -u 7 2>/dev/null || true
  exec 7>&-
}

naron_done() { # <message>
  [ -z "$_naron_nested" ] || return 0
  trap - EXIT
  naron_release
  naron_status "$_naron_stage" done "" "$1"
}

naron_fail() { # <error> <message>
  echo "[naron] $2" >&2
  [ -z "$_naron_nested" ] || exit 1
  trap - EXIT
  naron_status "$_naron_stage" failed "$1" "$2"
  exit 1
}

# A script that ends without naron_done or naron_fail (set -e, a signal) still says so, and says
# why when its output shows it.
_naron_exit() {
  local code=$?
  [ "$code" -eq 0 ] && return 0
  local kind=other
  [ -f "$NARON_LOG" ] && kind="$(naron_classify "$NARON_LOG")"
  case "$kind" in
    storage) naron_status "$_naron_stage" failed storage "The phone ran out of storage. Free some space and try again." ;;
    network) naron_status "$_naron_stage" failed network "The internet connection failed. Check it and try again." ;;
    dependency) naron_pkg_repair; naron_status "$_naron_stage" failed dependency "A package was left half installed. It was repaired: try again." ;;
    *) naron_status "$_naron_stage" failed other "Stopped with an error (code $code). The log shows why." ;;
  esac
}

naron_free_mb() { # free space on Termux's storage, in MB
  # Always succeeds (an empty answer means unknown): a failing df must never stop a setup.
  { df -Pk "${PREFIX:-/data/data/com.termux/files/usr}" 2>/dev/null | awk 'NR==2 { print int($4 / 1024) }'; } || true
}

naron_begin() { # <stage> <message> [need-MB]
  _naron_stage="$1"
  if [ -n "$_naron_nested" ]; then echo "[naron] $2"; return 0; fi
  mkdir -p "$NARON_HOME"
  # One setup at a time, whoever started it (the app, the bridge, a second tap): the lock lives
  # as long as this shell does, so a crashed run never leaves it stuck.
  exec 7>"$NARON_LOCK"
  if ! flock -n 7; then
    # The status file stays the running setup's.
    echo "[naron] Another Naron setup is already running. Wait for it to finish." >&2
    exit 75
  fi
  export NARON_SETUP_LOCKED=1
  # Keep what the setup prints (for the failure's reason and for the log Naron shows on request).
  # Truncate now, not in the background tee: a failure right away must not read an older run's log.
  : > "$NARON_LOG"
  exec > >(tee -a "$NARON_LOG") 2>&1
  trap _naron_exit EXIT
  naron_need "${3:-0}"
  naron_step "$2"
}

naron_stage() { # <stage> <message>: the next part of the same setup
  _naron_stage="$1"
  naron_step "$2"
}

naron_need() { # <MB>: stop with a clear reason if the phone has less free
  local need="${1:-0}" free
  free="$(naron_free_mb)"
  if [ -n "$free" ] && [ "$need" -gt 0 ] && [ "$free" -lt "$need" ]; then
    naron_fail storage "Not enough free storage: ${free} MB left, about ${need} MB needed. Free some space and try again."
  fi
}

# What went wrong with a failed download or package command, from its output.
naron_classify() { # <output-file>
  if grep -qiE 'no space left|disk quota|write error' "$1" 2>/dev/null; then echo storage
  elif grep -qiE 'could not resolve|temporary failure in name|connection (timed out|refused|reset)|network is unreachable|failed to connect|unable to connect|ETIMEDOUT|ENOTFOUND|ECONNRESET|Could not connect|Failed to fetch|SSL|certificate' "$1" 2>/dev/null; then echo network
  elif grep -qiE 'unmet dependencies|held broken packages|dpkg was interrupted|could not get lock' "$1" 2>/dev/null; then echo dependency
  else echo other; fi
}

# Runs a command, showing its output and keeping it, and fails with a classified reason.
naron_run() { # <failure-message> <command...>
  local msg="$1" log; shift
  log="$(mktemp "${TMPDIR:-$PREFIX/tmp}/naron-run-XXXXXX")"
  local rc=0 had_e=0
  case $- in *e*) had_e=1; set +e ;; esac
  "$@" 2>&1 | tee "$log"
  rc=${PIPESTATUS[0]}
  if [ "$had_e" -eq 1 ]; then set -e; fi
  if [ "$rc" -ne 0 ]; then
    local kind; kind="$(naron_classify "$log")"
    rm -f "$log"
    case "$kind" in
      storage) naron_fail storage "$msg The phone ran out of storage. Free some space and try again." ;;
      network) naron_fail network "$msg Check the internet connection and try again." ;;
      dependency) naron_pkg_repair; naron_fail dependency "$msg A package was left half installed; Naron repaired it, try again." ;;
      *) naron_fail other "$msg" ;;
    esac
  fi
  rm -f "$log"
}

naron_pkg_repair() { # finish what a killed pkg/apt run left behind; harmless when there is nothing
  local updates="${PREFIX:-/data/data/com.termux/files/usr}/var/lib/dpkg/updates"
  if [ -n "$(ls -A "$updates" 2>/dev/null)" ] || ! dpkg --audit >/dev/null 2>&1; then
    echo "[naron] Repairing an interrupted package install…"
    dpkg --configure -a 2>&1 || true
    apt-get -f install -y -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold 2>&1 || true
  fi
}
