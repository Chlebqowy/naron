#!/data/data/com.termux/files/usr/bin/bash
# Installs Google's official Antigravity CLI (agy) in Termux with Google's own installer
# (https://antigravity.google/cli/install.sh). On Termux it picks the official Android (Bionic)
# build, checks its SHA-512 and installs it unmodified, so no glibc, proot or patched fork is needed.
# Google publishes that build for arm64 only.
set -euo pipefail

export PREFIX="${PREFIX:-/data/data/com.termux/files/usr}"
export PATH="$PREFIX/bin:$HOME/.local/bin:$HOME/bin:$PATH"
export DEBIAN_FRONTEND=noninteractive

# One setup at a time, a status file for Naron, a storage check (naron-setup-lib.sh). A bridge older
# than this script drops the library from an update: then the script simply runs without it.
. "$(dirname "$0")/naron-setup-lib.sh" 2>/dev/null || {
  for f in naron_begin naron_stage naron_step naron_need naron_done naron_pkg_repair; do eval "$f() { :; }"; done
  naron_fail() { echo "$2" >&2; exit 1; }; naron_run() { shift; "$@"; }
}
naron_begin agent:agy "Installing Antigravity" 500

case "$(uname -m)" in
  aarch64|arm64) ;;
  *) echo "Google's Antigravity CLI for Android needs ARM64. Detected $(uname -m)." >&2; exit 1 ;;
esac

APT_OPTS="-y -o Dpkg::Options::=--force-confdef -o Dpkg::Options::=--force-confold"
TMP_DIR="${PREFIX}/tmp"
mkdir -p "$TMP_DIR"
INSTALLER_URL="https://antigravity.google/cli/install.sh"

echo "[1/3] Updating Termux keyring & package index..."
if ! apt-get update -y 2>&1; then
  echo "apt-get update reported a signing or mirror issue; refreshing official termux-keyring..."
  KEYRING_DEB="$TMP_DIR/termux-keyring.deb"
  if curl -fsSL "https://packages.termux.dev/apt/termux-main/pool/main/t/termux-keyring/termux-keyring_3.14_all.deb" -o "$KEYRING_DEB"; then
    dpkg -i "$KEYRING_DEB" || true
    rm -f "$KEYRING_DEB"
  fi
  apt-get update -y || true
fi

echo "[2/3] Ensuring base dependencies (curl, ca-certificates, tar, gzip, coreutils)..."
apt-get install $APT_OPTS ca-certificates resolv-conf curl tar gzip coreutils || true

echo "[3/3] Installing the Antigravity CLI with Google's installer..."
INSTALLER="$TMP_DIR/agy-install.sh"
curl -fsSL "$INSTALLER_URL" -o "$INSTALLER"

# Google's installer stops if agy already exists, so set the current one aside (restored on failure).
# This also retires the community build used before 2.2.1 (agy + agy.va39 in $PREFIX/bin).
BACKUP_DIR="$TMP_DIR/.agy-previous"
rm -rf "$BACKUP_DIR"
mkdir -p "$BACKUP_DIR"
for f in "$PREFIX/bin/agy" "$PREFIX/bin/agy.va39"; do
  [ -e "$f" ] && mv "$f" "$BACKUP_DIR/"
done
restore_previous() {
  for f in "$BACKUP_DIR"/*; do
    [ -e "$f" ] && mv "$f" "$PREFIX/bin/"
  done
  rm -rf "$BACKUP_DIR" "$INSTALLER"
}

# Termux has no /bin/bash, so run the script with Termux's bash instead of its shebang.
if ! bash "$INSTALLER" --dir "$PREFIX/bin"; then
  echo "Google's installer failed; keeping the previous agy." >&2
  restore_previous
  exit 1
fi
rm -rf "$BACKUP_DIR" "$INSTALLER"

echo "Verifying agy..."
if command -v agy >/dev/null 2>&1; then
  agy --version 2>&1 | grep -v "logging before" || true
  echo "Done! Installed agy at: $(command -v agy)"
  echo "Next: open the TUI tab (with CLI: agy) or Termux and run 'agy acp --login' to sign in."
  naron_done "Antigravity is installed"
else
  echo "Installer finished, but 'agy' was not found on PATH."
  exit 1
fi
