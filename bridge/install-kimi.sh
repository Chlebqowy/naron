#!/usr/bin/env bash
set -euo pipefail

export PATH="${PREFIX:-/usr}/bin:$HOME/.local/bin:$HOME/bin:$PATH"

# One setup at a time, a status file for Naron, a storage check (naron-setup-lib.sh). A bridge older
# than this script drops the library from an update: then the script simply runs without it.
. "$(dirname "$0")/naron-setup-lib.sh" 2>/dev/null || {
  for f in naron_begin naron_stage naron_step naron_need naron_done naron_pkg_repair; do eval "$f() { :; }"; done
  naron_fail() { echo "$2" >&2; exit 1; }; naron_run() { shift; "$@"; }
}
naron_begin agent:kimi "Installing Kimi Code" 600

# Moonshot's official package. The unscoped `kimi-code` on npm is someone else's tool, which
# Naron up to 3.1 prerelease 3 installed by mistake; it also owns the `kimi` command.
PACKAGE="@moonshot-ai/kimi-code"
NODE_NEEDED="24.15.0"

node_is_new_enough() {
  node -e 'const [a, b] = process.versions.node.split("."); const [c, d] = process.argv[1].split(".");
           process.exit(+a > +c || (+a === +c && +b >= +d) ? 0 : 1)' "$NODE_NEEDED" 2>/dev/null
}

if [ -n "${PREFIX:-}" ] && command -v pkg >/dev/null 2>&1; then
  echo "[1/3] Preparing Termux (Node.js $NODE_NEEDED+, ripgrep, fd)..."
  export DEBIAN_FRONTEND=noninteractive
  # Kimi Code searches with rg and fd and has no Android downloads of either.
  pkg install -y ripgrep fd || echo "Warning: could not install ripgrep/fd; Kimi Code's file search won't work." >&2
  if ! node_is_new_enough; then
    # Upgrade whichever Node.js package is installed; the two can't coexist.
    if dpkg -s nodejs-lts >/dev/null 2>&1; then pkg install -y nodejs-lts; else pkg install -y nodejs; fi
  fi
else
  echo "[1/3] Checking Node.js..."
fi
if ! node_is_new_enough; then
  echo "Kimi Code needs Node.js $NODE_NEEDED or later; found $(node --version 2>/dev/null || echo none). Update Node.js and try again." >&2
  exit 1
fi

echo "[2/3] Installing Kimi Code CLI ($PACKAGE)..."
if npm ls -g --depth=0 kimi-code >/dev/null 2>&1; then
  echo "Removing the unrelated 'kimi-code' package..."
  npm uninstall -g kimi-code
fi
npm install -g "$PACKAGE@latest"

echo "[3/3] Verifying kimi..."
if ! command -v kimi >/dev/null 2>&1; then
  echo "Installer finished, but 'kimi' was not found on PATH. Ensure npm's global bin directory is on PATH." >&2
  exit 1
fi
if ! kimi --version; then
  echo "'kimi' installed but failed to run." >&2
  exit 1
fi

echo "Installed kimi at: $(command -v kimi)"
echo "Done! Open the Kimi TUI tab (or run 'kimi') and use /login to sign in."
naron_done "Kimi Code is installed"
