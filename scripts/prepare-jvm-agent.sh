#!/usr/bin/env bash
# Download the pinned OpenTelemetry Java agent used by the Engine JVM tests and
# local JVM launches. The agent is never fetched at application runtime.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
VERSION="2.34.0"
SHA256="da44154cea128257779c8a782b9651fd7c0c6aa177cd3810f9a867ac8509555d"
URL="https://repo1.maven.org/maven2/io/opentelemetry/javaagent/opentelemetry-javaagent/${VERSION}/opentelemetry-javaagent-${VERSION}.jar"
DEST="${1:-$ROOT/agents/jvm/target/otel/opentelemetry-javaagent.jar}"

mkdir -p "$(dirname "$DEST")"
if [ -f "$DEST" ] && printf '%s  %s\n' "$SHA256" "$DEST" | sha256sum --check --status; then
  echo "OpenTelemetry Java agent ${VERSION} already prepared at $DEST"
  exit 0
fi

TMP="${DEST}.tmp"
curl --fail --location --silent --show-error --retry 3 "$URL" --output "$TMP"
if ! printf '%s  %s\n' "$SHA256" "$TMP" | sha256sum --check --status; then
  rm -f "$TMP"
  echo "OpenTelemetry Java agent checksum mismatch" >&2
  exit 1
fi
mv "$TMP" "$DEST"
echo "Prepared OpenTelemetry Java agent ${VERSION} at $DEST"
