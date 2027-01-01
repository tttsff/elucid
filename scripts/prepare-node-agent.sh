#!/usr/bin/env bash
# Install the pinned OpenTelemetry Node packages used by the Node adapter.
# The packages are never fetched at application runtime and are never written
# into a user's project.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
AGENT="${1:-$ROOT/agents/node}"

if ! command -v npm >/dev/null 2>&1; then
  echo "npm is required to prepare the Node agent" >&2
  exit 1
fi

npm ci --omit=dev --prefix "$AGENT"
test -f "$AGENT/node_modules/@opentelemetry/api/package.json"
test -f "$AGENT/preload.cjs"
test -f "$AGENT/register.cjs"
echo "Prepared Elucid Node agent at $AGENT"
