#!/usr/bin/env bash
# Install the pinned OpenTelemetry Python packages used by the Python adapter.
# The packages are never fetched at application runtime and are never written
# into a user's project or virtualenv.
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
AGENT="${1:-$ROOT/agents/python}"
if [ -n "${ENGINE_PYTHON_AGENT_PYTHON:-}" ]; then
  PYTHON="$ENGINE_PYTHON_AGENT_PYTHON"
elif command -v python3 >/dev/null 2>&1; then
  PYTHON=python3
elif command -v python >/dev/null 2>&1; then
  PYTHON=python
else
  echo "python3 is required to prepare the Python agent" >&2
  exit 1
fi

rm -rf "$AGENT/packages"
"$PYTHON" -m pip install \
  --disable-pip-version-check \
  --ignore-installed \
  --no-compile \
  --target "$AGENT/packages" \
  -r "$AGENT/requirements.txt"
test -f "$AGENT/packages/opentelemetry/sdk/trace/__init__.py"
test -f "$AGENT/bootstrap/sitecustomize.py"
test -f "$AGENT/elucid_python_register.py"
echo "Prepared Elucid Python agent at $AGENT"
