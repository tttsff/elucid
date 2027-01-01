#!/usr/bin/env bash
# Download the pinned js-debug adapter used by the debugger tests.
# The application never runs this script; a person installs the adapter
# from the Debug panel.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="1.151.0"
SHA256="e106f4b93e28240a6d02587709c9b243b866f0fa4a2db3fc44d6e7f69bef27d4"
URL="https://github.com/microsoft/vscode-js-debug/releases/download/v${VERSION}/js-debug-dap-v${VERSION}.tar.gz"
DEST="${1:-$ROOT/target/js-debug}"

checksum_ok() {
  local file="$1" actual=""
  if command -v sha256sum >/dev/null 2>&1; then
    actual="$(sha256sum "$file" | awk '{print $1}')"
  else
    actual="$(shasum -a 256 "$file" | awk '{print $1}')"
  fi
  [ "$actual" = "$SHA256" ]
}

if [ -f "$DEST/src/dapDebugServer.js" ]; then
  echo "js-debug ${VERSION} already prepared at $DEST"
  exit 0
fi

TMP="$(mktemp -d)"
trap 'rm -rf "$TMP"' EXIT
curl --fail --location --silent --show-error --retry 3 "$URL" --output "$TMP/js-debug.tar.gz"
if ! checksum_ok "$TMP/js-debug.tar.gz"; then
  echo "js-debug download did not match the pinned checksum" >&2
  exit 1
fi
tar -xzf "$TMP/js-debug.tar.gz" -C "$TMP"
rm -rf "$DEST"
mkdir -p "$(dirname "$DEST")"
mv "$TMP/js-debug" "$DEST"
test -f "$DEST/src/dapDebugServer.js"
echo "js-debug ${VERSION} prepared at $DEST"
