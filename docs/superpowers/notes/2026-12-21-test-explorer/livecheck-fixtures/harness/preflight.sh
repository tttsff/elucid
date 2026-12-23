#!/usr/bin/env bash
# Read-only tool preflight for the phase 2B Task 10 fixture set.
# Installs nothing, starts nothing, and writes no files. Missing optional
# tools are expected when they have not been staged yet.
set -u

LIVECHECKS="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
missing_core=0
missing_optional=0

report() {
  local name="$1"
  shift
  if ! command -v "$name" >/dev/null 2>&1; then
    printf '%-26s MISSING\n' "$name"
    return 1
  fi
  if [ "$#" -gt 0 ]; then
    local version
    version="$("$name" "$@" 2>&1 | head -n 1)"
    printf '%-26s %s\n' "$name" "${version:-present}"
  else
    printf '%-26s present\n' "$name"
  fi
  return 0
}

echo "== Core fixture tools =="
report cargo --version || missing_core=$((missing_core + 1))
report rustc --version || missing_core=$((missing_core + 1))
report node --version || missing_core=$((missing_core + 1))
report npm --version || missing_core=$((missing_core + 1))
report python3 --version || missing_core=$((missing_core + 1))

echo
echo "== Live UI harness tools (may exist only inside the disposable rootfs) =="
for tool in Xvfb openbox xdotool import bwrap sqlite3; do
  if command -v "$tool" >/dev/null 2>&1; then
    printf '%-26s present\n' "$tool"
  else
    printf '%-26s MISSING\n' "$tool"
    missing_optional=$((missing_optional + 1))
  fi
done

echo
echo "== Optional test-provider tools =="
if report cargo-nextest --version; then :; else missing_optional=$((missing_optional + 1)); fi
if report cargo-llvm-cov --version; then :; else missing_optional=$((missing_optional + 1)); fi

echo
echo "== Fixture-local Vitest =="
VITEST="$LIVECHECKS/vendor/vitest/node_modules/.bin/vitest"
if [ -x "$VITEST" ] && command -v node >/dev/null 2>&1; then
  printf '%-26s %s\n' "vendored vitest" "$(node "$LIVECHECKS/vendor/vitest/node_modules/vitest/vitest.mjs" --version 2>&1 | head -n 1)"
else
  printf '%-26s MISSING\n' "vendored vitest"
  missing_optional=$((missing_optional + 1))
fi
for package in @vitest/coverage-v8 @vitest/coverage-istanbul; do
  if [ -d "$LIVECHECKS/vendor/vitest/node_modules/$package" ]; then
    printf '%-26s present\n' "$package"
  else
    printf '%-26s MISSING\n' "$package"
    missing_optional=$((missing_optional + 1))
  fi
done

echo
echo "Core required tools missing: $missing_core"
echo "Optional/live-harness items missing: $missing_optional"
echo
echo "Node: use the pinned Node 24.24.0 for UI/package gates; fixtures were installed with it."
echo "Platform note: run the compiler checks and the CTRF scripts with Node/Python/Cargo only;"
echo "the X11, bwrap, and rootfs wrappers are execution-phase prerequisites, not prepared here."

exit 0
