#!/bin/sh
# Elucid installer for Linux (x86_64) and macOS (Apple Silicon).
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/<owner>/<repo>/main/scripts/install.sh | sh
#   (or: ELUCID_REPO=<owner>/<repo> sh scripts/install.sh)
#
# Options (environment):
#   ELUCID_REPO      GitHub "owner/repo" that hosts the releases (required unless set below)
#   ELUCID_VERSION   Release tag to install (default: latest)
#   ELUCID_DIR       Install directory (default: ~/.local/bin on Linux, ~/Applications on macOS)
#   ELUCID_NO_VERIFY Set to 1 to skip SHA-256 verification (not recommended)
#
# The script downloads a release asset, verifies its SHA-256 against the
# release's SHA256SUMS file, and installs the AppImage (Linux) or .app bundle
# (macOS). Building from source is documented in README.md.
set -eu

DEFAULT_REPO=""
REPO="${ELUCID_REPO:-$DEFAULT_REPO}"
VERSION="${ELUCID_VERSION:-}"
INSTALL_DIR="${ELUCID_DIR:-}"
NO_VERIFY="${ELUCID_NO_VERIFY:-0}"

say() { printf '%s\n' "elucid-install: $*" >&2; }
fail() { say "error: $*"; exit 1; }
have() { command -v "$1" >/dev/null 2>&1; }

[ -n "$REPO" ] || fail "set ELUCID_REPO=<owner>/<repo> (or fill DEFAULT_REPO in this script)"
command -v curl >/dev/null 2>&1 || fail "curl is required"
command -v tar >/dev/null 2>&1 || fail "tar is required"

OS=$(uname -s)
ARCH=$(uname -m)
case "$OS" in
  Linux) PLATFORM=linux ;;
  Darwin) PLATFORM=macos ;;
  *) fail "unsupported operating system: $OS (build from source instead: see README.md)" ;;
esac

case "$ARCH" in
  x86_64|amd64) ARCH=amd64 ;;
  arm64|aarch64) ARCH=arm64 ;;
  *) fail "unsupported architecture: $ARCH" ;;
esac

if [ "$PLATFORM" = linux ] && [ "$ARCH" != amd64 ]; then
  fail "no prebuilt Linux $ARCH package yet; build from source (README.md)"
fi
if [ "$PLATFORM" = macos ] && [ "$ARCH" != arm64 ]; then
  fail "no prebuilt Intel macOS package yet; build from source (docs/macos.md)"
fi

if [ -n "$VERSION" ]; then
  API="https://api.github.com/repos/$REPO/releases/tags/$VERSION"
else
  API="https://api.github.com/repos/$REPO/releases/latest"
fi

say "looking up $REPO ($PLATFORM/$ARCH)…"
RELEASE_JSON=$(curl -fsSL -H 'Accept: application/vnd.github+json' "$API") \
  || fail "could not reach GitHub releases for $REPO"

# Print matching asset URL from the release JSON (names are matched with shell globs).
asset_url() {
  printf '%s\n' "$RELEASE_JSON" | tr ',' '\n' \
    | sed -n 's/.*"browser_download_url"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' \
    | while IFS= read -r url || [ -n "$url" ]; do
        name=${url##*/}
        # shellcheck disable=SC2254
        case "$name" in
          $1) printf '%s\n' "$url"; break ;;
        esac
      done
}

TMP=$(mktemp -d "${TMPDIR:-/tmp}/elucid-install.XXXXXX")
cleanup() { rm -rf "$TMP"; }
trap cleanup EXIT INT TERM

if [ "$PLATFORM" = linux ]; then
  ASSET_URL=$(asset_url '*_amd64.AppImage')
  [ -n "$ASSET_URL" ] || fail "this release has no Linux AppImage asset (see the release page)"
  ARTIFACT="$TMP/$(basename "$ASSET_URL")"
  say "downloading $(basename "$ASSET_URL")…"
  curl -fL --retry 3 -o "$ARTIFACT" "$ASSET_URL" || fail "download failed"
  SUM_URL=$(asset_url 'SHA256SUMS')
  if [ "$NO_VERIFY" != 1 ] && [ -n "$SUM_URL" ]; then
    curl -fsSL -o "$TMP/SHA256SUMS" "$SUM_URL" || fail "could not fetch SHA256SUMS"
    EXPECTED=$(awk -v f="$(basename "$ARTIFACT")" '$2 == f || $2 == "*"f { print $1 }' "$TMP/SHA256SUMS")
    [ -n "$EXPECTED" ] || fail "SHA256SUMS has no entry for $(basename "$ARTIFACT")"
    if have sha256sum; then ACTUAL=$(sha256sum "$ARTIFACT" | awk '{print $1}')
    elif have shasum; then ACTUAL=$(shasum -a 256 "$ARTIFACT" | awk '{print $1}')
    else ACTUAL=""; fi
    if [ -n "$ACTUAL" ] && [ "$ACTUAL" != "$EXPECTED" ]; then
      fail "SHA-256 mismatch for $(basename "$ARTIFACT")"
    fi
    say "checksum verified"
  else
    say "warning: SHA-256 verification skipped"
  fi
  DEST="${INSTALL_DIR:-$HOME/.local/bin}"
  mkdir -p "$DEST"
  install -m 0755 "$ARTIFACT" "$DEST/elucid"
  say "installed $DEST/elucid"
  case ":$PATH:" in
    *":$DEST:"*) ;;
    *) say "note: $DEST is not in PATH; add: export PATH=\"$DEST:\$PATH\"" ;;
  esac
  say "run: elucid"
else
  ASSET_URL=$(asset_url '*-macos-arm64.app.tar.gz')
  [ -n "$ASSET_URL" ] || ASSET_URL=$(asset_url '*macos*arm64*.tar.gz')
  [ -n "$ASSET_URL" ] || fail "this release has no macOS arm64 .app archive asset (use the .dmg from the release page)"
  ARTIFACT="$TMP/$(basename "$ASSET_URL")"
  say "downloading $(basename "$ARTIFACT")…"
  curl -fL --retry 3 -o "$ARTIFACT" "$ASSET_URL" || fail "download failed"
  SUM_URL=$(asset_url 'SHA256SUMS')
  if [ "$NO_VERIFY" != 1 ] && [ -n "$SUM_URL" ]; then
    curl -fsSL -o "$TMP/SHA256SUMS" "$SUM_URL" || fail "could not fetch SHA256SUMS"
    EXPECTED=$(awk -v f="$(basename "$ARTIFACT")" '$2 == f || $2 == "*"f { print $1 }' "$TMP/SHA256SUMS")
    [ -n "$EXPECTED" ] || fail "SHA256SUMS has no entry for $(basename "$ARTIFACT")"
    ACTUAL=$(shasum -a 256 "$ARTIFACT" | awk '{print $1}')
    if [ "$ACTUAL" != "$EXPECTED" ]; then
      fail "SHA-256 mismatch for $(basename "$ARTIFACT")"
    fi
    say "checksum verified"
  else
    say "warning: SHA-256 verification skipped"
  fi
  DEST="${INSTALL_DIR:-$HOME/Applications}"
  mkdir -p "$DEST"
  tar -xzf "$ARTIFACT" -C "$DEST"
  APP=$(find "$DEST" -maxdepth 1 -name '*.app' -type d -print | head -n 1)
  [ -n "$APP" ] || fail "no .app bundle found in $(basename "$ARTIFACT")"
  # Unsigned builds carry the quarantine flag; clear it so Gatekeeper allows this app only.
  if have xattr; then xattr -dr com.apple.quarantine "$APP" 2>/dev/null || true; fi
  say "installed $APP"
  say "open it with: open \"$APP\""
  say "note: this build is unsigned; the quarantine flag was cleared for this app only. Control-click → Open also works."
fi
