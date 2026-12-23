#!/usr/bin/env bash
# Copy the fixture set into a fresh stage root for one disposable run.
#
# The intended use is an empty directory inside a fresh disposable rootfs.
# This script copies; it never mounts, starts, or deletes anything. It refuses
# to overwrite an existing projects/vendor tree or to write into a git worktree
# (including the Elucid repository).
#
# Usage:
#   stage-fixtures.sh <stage-root> [fixture ...]
#
# Result:
#   <stage-root>/projects/<fixture>
#   <stage-root>/vendor/vitest/{node_modules,package.json,package-lock.json}
#
# The fixture node_modules symlinks are ../../vendor/vitest/node_modules, so
# the <stage-root>/projects/<fixture> layout is required for them to resolve.
# The app inside the rootfs must open <stage-root>/projects/<fixture> as its
# project path after the stage root has been placed there.
set -euo pipefail

LIVECHECKS="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"

if [ "$#" -lt 1 ]; then
  sed -n '2,17p' "$0" >&2
  exit 2
fi

STAGE_ARG="$1"
shift

if ! command -v realpath >/dev/null 2>&1; then
  echo "stage-fixtures: realpath is required" >&2
  exit 1
fi

STAGE="$(realpath -m -- "$STAGE_ARG")"
if [ -z "$STAGE" ] || [ "$STAGE" = "/" ]; then
  echo "stage-fixtures: refusing unsafe stage root" >&2
  exit 1
fi

# Do not stage inside any git worktree, including the Elucid repository.
scan="$STAGE"
while [ "$scan" != "/" ]; do
  if [ -e "$scan/.git" ]; then
    echo "stage-fixtures: refusing to write inside a git worktree: $STAGE" >&2
    exit 1
  fi
  scan="$(dirname -- "$scan")"
done

FIXTURES=()
if [ "$#" -eq 0 ]; then
  while IFS= read -r name; do
    FIXTURES+=("$name")
  done < <(find "$LIVECHECKS/fixtures" -mindepth 1 -maxdepth 1 -type d -printf '%f\n' | sort)
else
  FIXTURES=("$@")
fi

if [ "${#FIXTURES[@]}" -eq 0 ]; then
  echo "stage-fixtures: no fixtures selected" >&2
  exit 1
fi

PROJECTS="$STAGE/projects"
VENDOR="$STAGE/vendor"

if [ -e "$PROJECTS" ] || [ -L "$PROJECTS" ] || [ -e "$VENDOR" ] || [ -L "$VENDOR" ]; then
  echo "stage-fixtures: refusing to overwrite existing stage contents under $STAGE" >&2
  echo "stage-fixtures: use a fresh stage root per run" >&2
  exit 1
fi

for fixture in "${FIXTURES[@]}"; do
  case "$fixture" in
    /*|*/*|.|..)
      echo "stage-fixtures: invalid fixture name: $fixture" >&2
      exit 1
      ;;
  esac
  if [ ! -d "$LIVECHECKS/fixtures/$fixture" ]; then
    echo "stage-fixtures: no such fixture: $fixture" >&2
    exit 1
  fi
done

mkdir -p "$PROJECTS"
mkdir -p "$VENDOR/vitest"

for fixture in "${FIXTURES[@]}"; do
  cp -a -- "$LIVECHECKS/fixtures/$fixture" "$PROJECTS/$fixture"
done

cp -a -- "$LIVECHECKS/vendor/vitest/node_modules" "$VENDOR/vitest/node_modules"
cp -a -- "$LIVECHECKS/vendor/vitest/package.json" "$VENDOR/vitest/package.json"
cp -a -- "$LIVECHECKS/vendor/vitest/package-lock.json" "$VENDOR/vitest/package-lock.json"

# Re-assert the properties the primary CTRF fixtures depend on.
for config in "$PROJECTS"/t10-ctrf*/.engine/tests.json; do
  [ -f "$config" ] && chmod 0444 -- "$config"
done
if [ -f "$PROJECTS/t10-ctrf-errors/.engine/test-reports/stale.json" ]; then
  touch -d '2024-01-01T00:00:00Z' -- "$PROJECTS/t10-ctrf-errors/.engine/test-reports/stale.json"
fi

for project in "$PROJECTS"/*; do
  if [ -L "$project/node_modules" ]; then
    if [ ! -f "$project/node_modules/.bin/vitest" ]; then
      echo "stage-fixtures: vendored Vitest is missing for $project" >&2
      exit 1
    fi
  fi
done

echo "Staged ${#FIXTURES[@]} fixture(s) under: $PROJECTS"
echo "Staged vendored Vitest under: $VENDOR/vitest/node_modules"
echo "No process, container, or app was started; no live data was read."
echo "Open the staged project path inside the disposable rootfs, not a host path."
