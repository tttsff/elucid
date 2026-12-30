#!/usr/bin/env bash
# Download the pinned OpenTelemetry Java agent used by the Engine JVM tests and
# local JVM launches. The agent is never fetched at application runtime.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="2.34.0"
SHA256="da44154cea128257779c8a782b9651fd7c0c6aa177cd3810f9a867ac8509555d"
URL="https://repo1.maven.org/maven2/io/opentelemetry/javaagent/opentelemetry-javaagent/${VERSION}/opentelemetry-javaagent-${VERSION}.jar"
DEST="${1:-$ROOT/agents/jvm/target/otel/opentelemetry-javaagent.jar}"

SHA256_CMD=""
if command -v sha256sum >/dev/null 2>&1; then
  SHA256_CMD="sha256sum"
elif command -v shasum >/dev/null 2>&1; then
  SHA256_CMD="shasum"
else
  echo "neither sha256sum nor shasum is available" >&2
  exit 1
fi
checksum_ok() {
  local file="$1" actual=""
  if [ "$SHA256_CMD" = "sha256sum" ]; then
    actual="$(sha256sum "$file" 2>/dev/null | awk '{print $1}')" || return 1
  else
    actual="$(shasum -a 256 "$file" 2>/dev/null | awk '{print $1}')" || return 1
  fi
  [ -n "$actual" ] && [ "$actual" = "$SHA256" ]
}

mkdir -p "$(dirname "$DEST")"
if [ -f "$DEST" ] && checksum_ok "$DEST"; then
  echo "OpenTelemetry Java agent ${VERSION} already prepared at $DEST"
  exit 0
fi

TMP="${DEST}.tmp"
curl --fail --location --silent --show-error --retry 3 "$URL" --output "$TMP"
if ! checksum_ok "$TMP"; then
  rm -f "$TMP"
  echo "OpenTelemetry Java agent checksum mismatch" >&2
  exit 1
fi
mv "$TMP" "$DEST"
echo "Prepared OpenTelemetry Java agent ${VERSION} at $DEST"
