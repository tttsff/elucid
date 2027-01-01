#!/bin/sh
# Elucid installer for Linux (x86_64) and macOS (Apple Silicon).
#
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/tttsff/elucid/main/scripts/install.sh | sh
#   (or: sh scripts/install.sh)
#
# Environment:
#   ELUCID_REPO      GitHub "owner/repo" that hosts the releases (default: tttsff/elucid)
#   ELUCID_VERSION   Release tag to install (default: latest)
#   ELUCID_DIR       Where the `elucid` command is installed (default: ~/.local/bin)
#   ELUCID_DATA_DIR  Linux payload directory (default: ${XDG_DATA_HOME:-~/.local/share}/elucid)
#   ELUCID_APP_DIR   macOS application directory (default: ~/Applications)
#   ELUCID_NO_VERIFY Set to 1 to skip SHA-256 verification (not recommended)
#
# The script downloads a release asset, verifies its SHA-256 against the
# release's SHA256SUMS file, installs the AppImage (Linux) or .app bundle
# (macOS), and installs an `elucid` command that starts the app and updates it:
#
#   elucid            start Elucid
#   elucid update     download and install the latest release
#   elucid --version  print the installed version
#   elucid --help     show usage
#   elucid uninstall  remove the app and the command
set -eu

DEFAULT_REPO="tttsff/elucid"
REPO="${ELUCID_REPO:-$DEFAULT_REPO}"
VERSION="${ELUCID_VERSION:-}"
BIN_DIR="${ELUCID_DIR:-$HOME/.local/bin}"
DATA_DIR="${ELUCID_DATA_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/elucid}"
APP_DIR="${ELUCID_APP_DIR:-$HOME/Applications}"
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

TAG=$(printf '%s\n' "$RELEASE_JSON" \
  | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' | head -n 1)
[ -n "$TAG" ] || TAG="${VERSION:-latest}"
DISPLAY_VERSION=${TAG#v}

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
else
  ASSET_URL=$(asset_url '*-macos-arm64.app.tar.gz')
  [ -n "$ASSET_URL" ] || ASSET_URL=$(asset_url '*macos*arm64*.tar.gz')
  [ -n "$ASSET_URL" ] || fail "this release has no macOS arm64 .app archive asset (use the .dmg from the release page)"
fi

ARTIFACT="$TMP/$(basename "$ASSET_URL")"
say "downloading $(basename "$ARTIFACT")…"
curl -fL --retry 3 -o "$ARTIFACT" "$ASSET_URL" || fail "download failed"

SUM_URL=$(asset_url 'SHA256SUMS')
if [ "$NO_VERIFY" != 1 ] && [ -n "$SUM_URL" ]; then
  curl -fsSL -o "$TMP/SHA256SUMS" "$SUM_URL" || fail "could not fetch SHA256SUMS"
  EXPECTED=$(awk -v f="$(basename "$ARTIFACT")" '$2 == f || $2 == "*"f { print $1 }' "$TMP/SHA256SUMS")
  [ -n "$EXPECTED" ] || fail "SHA256SUMS has no entry for $(basename "$ARTIFACT")"
  if have sha256sum; then ACTUAL=$(sha256sum "$ARTIFACT" | awk '{print $1}')
  elif have shasum; then ACTUAL=$(shasum -a 256 "$ARTIFACT" | awk '{print $1}')
  else ACTUAL=""; fi
  [ -n "$ACTUAL" ] || fail "no SHA-256 tool found (sha256sum or shasum)"
  [ "$ACTUAL" = "$EXPECTED" ] || fail "SHA-256 mismatch for $(basename "$ARTIFACT")"
  say "checksum verified"
else
  say "warning: SHA-256 verification skipped"
fi

if [ "$PLATFORM" = linux ]; then
  mkdir -p "$DATA_DIR"
  install -m 0755 "$ARTIFACT" "$DATA_DIR/Elucid.AppImage"
  LAUNCH="$DATA_DIR/Elucid.AppImage"
  say "installed $LAUNCH"
else
  mkdir -p "$APP_DIR"
  TOP=$(tar -tzf "$ARTIFACT" | head -n 1)
  TOP=${TOP%%/*}
  case "$TOP" in
    *.app) ;;
    *) fail "unexpected archive layout in $(basename "$ARTIFACT")" ;;
  esac
  rm -rf "$APP_DIR/$TOP"
  tar -xzf "$ARTIFACT" -C "$APP_DIR"
  LAUNCH="$APP_DIR/$TOP"
  [ -d "$LAUNCH" ] || fail "no .app bundle found in $(basename "$ARTIFACT")"
  # Unsigned builds carry the quarantine flag; clear it so Gatekeeper allows this app only.
  if have xattr; then xattr -dr com.apple.quarantine "$LAUNCH" 2>/dev/null || true; fi
  say "installed $LAUNCH"
  say "note: this build is unsigned; the quarantine flag was cleared for this app only. Control-click → Open also works."
fi

cat <<'LAUNCHER' > "$TMP/elucid"
#!/bin/sh
# Elucid launcher installed by scripts/install.sh
REPO='@REPO@'
VERSION='@VERSION@'
PLATFORM='@PLATFORM@'
LAUNCH='@LAUNCH@'
BIN_DIR='@BIN_DIR@'
DATA_DIR='@DATA_DIR@'
APP_DIR='@APP_DIR@'

case "${1:-}" in
  update)
    printf 'elucid: checking for the latest release…\n' >&2
    if ! command -v curl >/dev/null 2>&1; then
      echo "elucid: curl is required to update" >&2
      exit 1
    fi
    curl -fsSL "https://raw.githubusercontent.com/$REPO/main/scripts/install.sh" \
      | ELUCID_REPO="$REPO" ELUCID_DIR="$BIN_DIR" ELUCID_DATA_DIR="$DATA_DIR" \
        ELUCID_APP_DIR="$APP_DIR" sh
    ;;
  --version|-V|version)
    printf 'elucid %s\n' "$VERSION"
    ;;
  --help|-h|help)
    cat <<'USAGE'
Usage: elucid [command]

Start Elucid with no command.

Commands:
  update       Download and install the latest release
  uninstall    Remove the installed app and this command
  version      Print the installed version
  stories      Read masked Stories when another-agent access is on
  stories-mcp  MCP server that other agents start to read Stories
  help         Show this help
USAGE
    ;;
  uninstall)
    [ -n "$LAUNCH" ] && rm -rf "$LAUNCH"
    if [ "$PLATFORM" != macos ] && [ -d "$DATA_DIR" ]; then rmdir "$DATA_DIR" 2>/dev/null || true; fi
    rm -f "$BIN_DIR/elucid"
    echo "elucid: removed $LAUNCH and $BIN_DIR/elucid"
    ;;
  stories|stories-mcp)
    # MCP and the JSON reader need this process's stdin and stdout.
    # `open -a` would detach them from the other agent.
    [ -e "$LAUNCH" ] || { echo "elucid: installed app not found at $LAUNCH; run: elucid update" >&2; exit 1; }
    if [ "$PLATFORM" = macos ]; then
      exec "$LAUNCH/Contents/MacOS/elucid" "$@"
    else
      exec "$LAUNCH" "$@"
    fi
    ;;
  *)
    [ -e "$LAUNCH" ] || { echo "elucid: installed app not found at $LAUNCH; run: elucid update" >&2; exit 1; }
    if [ "$PLATFORM" = macos ]; then
      exec open -n -a "$LAUNCH" --args "$@"
    else
      exec "$LAUNCH" "$@"
    fi
    ;;
esac
LAUNCHER

sed_escape() { printf '%s' "$1" | sed 's/[\\&|]/\\&/g'; }
mkdir -p "$BIN_DIR"
sed -e "s|@REPO@|$(sed_escape "$REPO")|g" \
    -e "s|@VERSION@|$(sed_escape "$DISPLAY_VERSION")|g" \
    -e "s|@PLATFORM@|$(sed_escape "$PLATFORM")|g" \
    -e "s|@LAUNCH@|$(sed_escape "$LAUNCH")|g" \
    -e "s|@BIN_DIR@|$(sed_escape "$BIN_DIR")|g" \
    -e "s|@DATA_DIR@|$(sed_escape "$DATA_DIR")|g" \
    -e "s|@APP_DIR@|$(sed_escape "$APP_DIR")|g" \
    "$TMP/elucid" > "$BIN_DIR/elucid"
chmod 0755 "$BIN_DIR/elucid"
say "installed $BIN_DIR/elucid"
case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *) say "note: $BIN_DIR is not in PATH; add: export PATH=\"$BIN_DIR:\$PATH\"" ;;
esac
say "run: elucid   (update later with: elucid update)"
