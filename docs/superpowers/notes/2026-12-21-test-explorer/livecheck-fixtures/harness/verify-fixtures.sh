#!/usr/bin/env bash
# Fixture-only self-check for the phase 2B Task 10 live-check set.
#
# Copies the fixtures and vendored Vitest into a disposable work directory
# under this tree, runs Cargo compile checks, runs the Vitest fixtures with the
# same reporters the provider uses, exercises the CTRF fixture commands, and
# syntax-checks the Node server and Python agent stub. It does NOT start the
# Elucid app, Xvfb, a browser, a container, or the agent stub server.
#
# Usage:
#   harness/verify-fixtures.sh [--with-slow] [--keep-work]
#   NODE_BIN=/path/to/node24/bin/node harness/verify-fixtures.sh --with-slow
#
# Options:
#   --with-slow  Also execute the two 8-second slow fixtures (default: list/compile only).
#   --keep-work  Keep the disposable work directory for inspection.
set -u -o pipefail

LIVECHECKS="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.." && pwd)"
WITH_SLOW=0
KEEP_WORK=0

usage() {
  sed -n '2,18p' "$0"
}

while [ "$#" -gt 0 ]; do
  case "$1" in
    --with-slow) WITH_SLOW=1 ;;
    --keep-work) KEEP_WORK=1 ;;
    -h|--help) usage; exit 0 ;;
    *) echo "verify-fixtures: unknown argument: $1" >&2; usage >&2; exit 2 ;;
  esac
  shift
done

if [ -n "${NODE_BIN:-}" ]; then
  NODE_PATH="$(command -v -- "$NODE_BIN" 2>/dev/null || true)"
  if [ -z "$NODE_PATH" ]; then
    echo "verify-fixtures: NODE_BIN is not executable: $NODE_BIN" >&2
    exit 1
  fi
  NODE_DIR="$(cd -- "$(dirname -- "$NODE_PATH")" && pwd)"
  PATH="$NODE_DIR:$PATH"
  export PATH
fi

for tool in cargo node python3 mktemp timeout realpath; do
  if ! command -v "$tool" >/dev/null 2>&1; then
    echo "verify-fixtures: required tool not found: $tool" >&2
    exit 1
  fi
done

PASS_COUNT=0
FAIL_COUNT=0

pass_check() {
  PASS_COUNT=$((PASS_COUNT + 1))
  printf 'PASS  %s\n' "$1"
}

fail_check() {
  FAIL_COUNT=$((FAIL_COUNT + 1))
  printf 'FAIL  %s\n' "$1"
}

WORK="$(mktemp -d "$LIVECHECKS/.work-verify.XXXXXX")"
STAGE="$WORK/stage"
PROJECTS="$STAGE/projects"

cleanup() {
  if [ "$KEEP_WORK" -eq 1 ]; then
    echo "Kept work directory: $WORK"
    return
  fi
  case "$WORK" in
    "$LIVECHECKS"/.work-verify.*) rm -rf -- "$WORK" ;;
    *) echo "verify-fixtures: refusing to delete unexpected work directory: $WORK" >&2 ;;
  esac
}
trap cleanup EXIT

mkdir -p "$WORK/logs" "$WORK/tmp" "$WORK/cargo-home" "$WORK/cache"
export TMPDIR="$WORK/tmp"
export XDG_CACHE_HOME="$WORK/cache"
export CARGO_HOME="$WORK/cargo-home"
export CARGO_NET_OFFLINE=true
export PYTHONDONTWRITEBYTECODE=1

echo "Node:    $(node --version)"
echo "Cargo:   $(cargo --version)"
echo "Python:  $(python3 --version)"
echo "Workdir: $WORK"
echo

if bash "$LIVECHECKS/harness/stage-fixtures.sh" "$STAGE" > "$WORK/logs/stage.log" 2>&1; then
  pass_check "stage-fixtures.sh created a fresh projects/vendor stage"
else
  fail_check "stage-fixtures.sh failed"
  cat "$WORK/logs/stage.log"
  echo
  echo "Fixture self-check: $PASS_COUNT passed, $FAIL_COUNT failed"
  exit 1
fi

# --- Cargo: compile only; do not run intentionally failing/slow test bodies. ---
for crate in t10-cargo t10-cargo-empty t10-cargo-slow; do
  log="$WORK/logs/cargo-$crate.log"
  (
    cd "$PROJECTS/$crate" &&
      timeout 180 cargo test --offline --locked --no-run
  ) > "$log" 2>&1
  status=$?
  if [ "$status" -eq 0 ]; then
    pass_check "cargo test --no-run: $crate"
  else
    fail_check "cargo test --no-run: $crate (exit $status)"
    tail -n 20 "$log"
  fi
done

log="$WORK/logs/cargo-t10-cargo-compile-error.log"
(
  cd "$PROJECTS/t10-cargo-compile-error" &&
    timeout 180 cargo test --offline --locked --no-run
) > "$log" 2>&1
status=$?
if [ "$status" -ne 0 ] &&
  grep -q 'E0308' "$log" &&
  grep -q 'could not compile' "$log"; then
  pass_check "cargo compile-error fixture fails with E0308 (expected)"
else
  fail_check "cargo compile-error fixture did not fail with the expected E0308 output (exit $status)"
  tail -n 20 "$log"
fi

# --- Cargo discovery lists: names only; no test bodies are executed. ---
run_cargo_list_check() {
  local crate="$1"
  local mode="$2"
  local out="$WORK/logs/cargo-list-$crate.out"
  local err="$WORK/logs/cargo-list-$crate.err"
  local status

  (
    cd "$PROJECTS/$crate" &&
      timeout 180 cargo test --offline --locked --color never -- --list
  ) > "$out" 2> "$err"
  status=$?
  if [ "$status" -ne 0 ]; then
    fail_check "cargo test -- --list: $crate (exit $status)"
    tail -n 10 "$err"
    return
  fi
  if python3 - "$out" "$mode" <<'PY'
import sys

stdout = open(sys.argv[1], encoding="utf-8").read()
mode = sys.argv[2]
names = sorted(line[: -len(": test")] for line in stdout.splitlines() if line.endswith(": test"))
expected = {
    "base": [
        "integration_pass",
        "macro_generated_test",
        "tests::adds_numbers",
        "tests::bin_smoke_passes",
        "tests::fails_on_purpose",
        "tests::is_ignored_for_later",
        "tests::shell_name_is_plain_identifier",
    ],
    "empty": [],
    "slow": ["slow_cancellation_probe"],
}[mode]
if names != expected:
    print("unexpected cargo test names:", names)
    raise SystemExit(1)
print(f"cargo {mode} discovery names: {len(names)}")
PY
  then
    pass_check "cargo test -- --list: $crate names/counts ($mode)"
  else
    fail_check "cargo test -- --list: $crate name/count check failed"
  fi
}

run_cargo_list_check t10-cargo base
run_cargo_list_check t10-cargo-empty empty
run_cargo_list_check t10-cargo-slow slow

# --- Vitest base: exact provider-style list/run commands, run in the copy. ---
base="$PROJECTS/t10-vitest"

(
  cd "$base" &&
    timeout 120 node_modules/.bin/vitest list --json --includeTaskLocation
) > "$WORK/logs/vitest-list.json" 2> "$WORK/logs/vitest-list.err"
status=$?
if [ "$status" -eq 0 ]; then
  pass_check "vitest list --json --includeTaskLocation (t10-vitest)"
else
  fail_check "vitest list failed (exit $status)"
  tail -n 20 "$WORK/logs/vitest-list.err"
fi

if python3 - "$WORK/logs/vitest-list.json" <<'PY'
import json
import sys

try:
    entries = json.load(open(sys.argv[1], encoding="utf-8"))
except Exception as exc:
    print(f"list JSON unreadable: {exc}")
    raise SystemExit(1)

names = {entry.get("name") for entry in entries}
required = {
    "calculator > addition > adds two numbers",
    "calculator > subtracts two numbers",
    "calculator > fails on purpose",
    "does not inherit preview session environment",
    "handles $HOME and ; safely",
    "renders <b>not HTML</b> and $(touch T10_SHELL_PROBE) literally",
}
missing = sorted(required - names)
if missing:
    print("list is missing expected names:", missing)
    raise SystemExit(1)
print(f"vitest list has {len(entries)} entries; static skipped tests are omitted by Vitest 5.1.2")
PY
then
  pass_check "vitest list contains the expected six discoverable tests"
else
  fail_check "vitest list content check failed"
fi

(
  cd "$base" &&
    timeout 120 node_modules/.bin/vitest run --reporter=tap --reporter=json \
      --outputFile.json="$WORK/logs/vitest-run.json" --includeTaskLocation
) > "$WORK/logs/vitest-run.tap" 2> "$WORK/logs/vitest-run.err"
status=$?
if [ "$status" -eq 1 ]; then
  pass_check "vitest run exits 1 because of the intentional failing test"
else
  fail_check "vitest run should exit 1; got $status"
  tail -n 20 "$WORK/logs/vitest-run.err"
fi

if python3 - "$WORK/logs/vitest-run.json" <<'PY'
import json
import sys

try:
    report = json.load(open(sys.argv[1], encoding="utf-8"))
except Exception as exc:
    print(f"run report unreadable: {exc}")
    raise SystemExit(1)

counts = (
    report.get("numTotalTests"),
    report.get("numPassedTests"),
    report.get("numFailedTests"),
    report.get("numPendingTests"),
)
if counts != (7, 5, 1, 1):
    print("unexpected vitest totals (total, passed, failed, pending):", counts)
    raise SystemExit(1)
failed_titles = [
    assertion.get("title")
    for suite in report.get("testResults", [])
    for assertion in suite.get("assertionResults", [])
    if assertion.get("status") == "failed"
]
skipped_titles = [
    assertion.get("title")
    for suite in report.get("testResults", [])
    for assertion in suite.get("assertionResults", [])
    if assertion.get("status") == "skipped"
]
if failed_titles != ["fails on purpose"]:
    print("unexpected failed titles:", failed_titles)
    raise SystemExit(1)
if skipped_titles != ["is skipped for later"]:
    print("unexpected skipped titles:", skipped_titles)
    raise SystemExit(1)
print("vitest run totals: 7 tests = 5 passed, 1 failed, 1 skipped")
PY
then
  pass_check "vitest run yields 5 passed / 1 failed / 1 skipped"
else
  fail_check "vitest run count check failed"
fi

if find "$WORK" -name T10_SHELL_PROBE -print -quit | grep -q .; then
  fail_check "the shell-probe filename was created (argv was not treated literally)"
else
  pass_check "no T10_SHELL_PROBE file was created"
fi

# --- Vitest collector-error variant. ---
collector="$PROJECTS/t10-vitest-collector-error"
(
  cd "$collector" &&
    timeout 120 node_modules/.bin/vitest list --json --includeTaskLocation
) > "$WORK/logs/vitest-collector-list.json" 2> "$WORK/logs/vitest-collector-list.err"
collector_list_status=$?
if [ "$collector_list_status" -eq 0 ]; then
  if python3 - "$WORK/logs/vitest-collector-list.json" <<'PY'
import json
import sys

entries = json.load(open(sys.argv[1], encoding="utf-8"))
if not any(entry.get("name") == "never collected" for entry in entries):
    print("collector-error list did not include 'never collected'")
    raise SystemExit(1)
print("collector-error list still reports the test; the failure is at run time")
PY
  then
    pass_check "collector-error fixture discovery exposes 'never collected'"
  else
    fail_check "collector-error list content check failed"
  fi
else
  echo "NOTE  collector-error discovery failed visibly (exit $collector_list_status); the provider's source-scan fallback is acceptable."
  pass_check "collector-error fixture has a visible discovery error or a run-level collector error"
fi

(
  cd "$collector" &&
    timeout 120 node_modules/.bin/vitest run --reporter=tap --reporter=json \
      --outputFile.json="$WORK/logs/vitest-collector-run.json" --includeTaskLocation \
      src/collector.test.ts
) > "$WORK/logs/vitest-collector-run.tap" 2> "$WORK/logs/vitest-collector-run.err"
status=$?
if [ "$status" -ne 0 ] &&
  grep -q "Cannot find module './definitely-missing-module'" \
    "$WORK/logs/vitest-collector-run.tap" "$WORK/logs/vitest-collector-run.err" 2>/dev/null; then
  pass_check "collector-error fixture run fails at collection (exit $status)"
else
  fail_check "collector-error fixture did not fail with the missing-module error (exit $status)"
  tail -n 20 "$WORK/logs/vitest-collector-run.tap"
fi

# --- Vitest slow variant. ---
slow="$PROJECTS/t10-vitest-slow"
(
  cd "$slow" &&
    timeout 120 node_modules/.bin/vitest list --json --includeTaskLocation
) > "$WORK/logs/vitest-slow-list.json" 2> "$WORK/logs/vitest-slow-list.err"
status=$?
if [ "$status" -eq 0 ] &&
  python3 - "$WORK/logs/vitest-slow-list.json" <<'PY'
import json
import sys

entries = json.load(open(sys.argv[1], encoding="utf-8"))
if not any(entry.get("name") == "T10_LONGRUN slow cancellation probe" for entry in entries):
    print("slow fixture name missing from list")
    raise SystemExit(1)
PY
then
  pass_check "slow fixture lists T10_LONGRUN slow cancellation probe"
else
  fail_check "slow fixture list check failed"
fi

if [ "$WITH_SLOW" -eq 1 ]; then
  (
    cd "$slow" &&
      timeout 120 node_modules/.bin/vitest run --reporter=tap --reporter=json \
        --outputFile.json="$WORK/logs/vitest-slow-run.json" --includeTaskLocation
  ) > "$WORK/logs/vitest-slow-run.tap" 2> "$WORK/logs/vitest-slow-run.err"
  status=$?
  if [ "$status" -eq 0 ] &&
    python3 - "$WORK/logs/vitest-slow-run.json" <<'PY'
import json
import sys

report = json.load(open(sys.argv[1], encoding="utf-8"))
if (report.get("numTotalTests"), report.get("numPassedTests"), report.get("numFailedTests")) != (1, 1, 0):
    print("slow fixture run counts are not 1/1/0")
    raise SystemExit(1)
PY
  then
    pass_check "slow fixture run passes after the 8 s sleep"
  else
    fail_check "slow fixture run failed (exit $status)"
  fi
else
  echo "NOTE  slow fixture bodies not executed (pass --with-slow to run them)."
fi

# --- Vitest missing-binary variant. ---
if [ ! -e "$PROJECTS/t10-vitest-missing/node_modules" ] &&
  [ ! -x "$PROJECTS/t10-vitest-missing/node_modules/.bin/vitest" ]; then
  pass_check "missing-vitest fixture has no local Vitest binary"
else
  fail_check "missing-vitest fixture unexpectedly has a local Vitest binary"
fi

# --- Node server syntax only; never started. ---
if (cd "$base" && node --check server.js) > "$WORK/logs/node-server-check.log" 2>&1; then
  pass_check "t10-vitest/server.js passes node --check (not started)"
else
  fail_check "server.js syntax check failed"
  cat "$WORK/logs/node-server-check.log"
fi

# --- Python agent stub syntax, tool-block shape and tool-arg files; never started. ---
if python3 - "$LIVECHECKS/harness/agent_stub.py" "$LIVECHECKS" <<'PY'
import ast
import importlib.util
import json
import pathlib
import sys

stub_path = pathlib.Path(sys.argv[1])
ast.parse(stub_path.read_text(encoding="utf-8"))
spec = importlib.util.spec_from_file_location("t10_agent_stub_check", stub_path)
module = importlib.util.module_from_spec(spec)
assert spec.loader is not None
spec.loader.exec_module(module)
message = module.tool_message(
    "prose",
    "run_tests",
    {"provider_id": "vitest", "root_id": "vitest", "profile_id": "run", "scope": {"type": "all"}},
)
if "```engine-tool\n" not in message:
    print("tool message has no engine-tool fence")
    raise SystemExit(1)
payload = message.split("```engine-tool\n", 1)[1].split("\n```", 1)[0]
parsed = json.loads(payload)
if parsed.get("tool") != "run_tests" or parsed.get("arguments", {}).get("scope", {}).get("type") != "all":
    print("tool message shape is unexpected")
    raise SystemExit(1)
arg_files = sorted((pathlib.Path(sys.argv[2]) / "harness").glob("agent-tool-args-*.json"))
if not arg_files:
    print("no agent-tool-args-*.json files found")
    raise SystemExit(1)
for path in arg_files:
    document = json.loads(path.read_text(encoding="utf-8"))
    for key in ("provider_id", "root_id", "profile_id", "scope"):
        if key not in document:
            print(f"{path.name} is missing {key}")
            raise SystemExit(1)
print("agent stub syntax, tool block, and argument JSON files checked; server not started")
PY
then
  pass_check "agent stub is syntactically valid and emits a well-formed run_tests block"
else
  fail_check "agent stub static check failed"
fi

# --- CTRF fixture commands and reports. ---
if python3 - "$STAGE" <<'PY'
import hashlib
import json
import subprocess
import sys
from pathlib import Path

stage = Path(sys.argv[1])
failures = []


def check(condition: bool, label: str) -> None:
    print(("OK   " if condition else "FAIL ") + label)
    if not condition:
        failures.append(label)


def read_bytes(path: Path) -> bytes:
    return path.read_bytes()


def run_command(project: Path, command: dict) -> subprocess.CompletedProcess:
    return subprocess.run(
        [command["program"], *command["args"]],
        cwd=project,
        capture_output=True,
        text=True,
        timeout=60,
    )


def valid_config(project: Path) -> dict:
    config_path = project / ".engine" / "tests.json"
    config = json.loads(config_path.read_text(encoding="utf-8"))
    check(config.get("version") == 1, f"{project.name}: config version 1")
    ids = [command["id"] for command in config["commands"]]
    check(len(ids) == len(set(ids)), f"{project.name}: command ids unique")
    for command in config["commands"]:
        report = command.get("report", {})
        if report.get("format") != "ctrf" or not report.get("path", "").startswith(".engine/test-reports/"):
            check(False, f"{project.name}/{command['id']}: report must be CTRF under .engine/test-reports/")
        if "coverage" in command:
            coverage = command["coverage"]
            if coverage.get("format") != "istanbul-json-summary" or not coverage.get(
                "path", ""
            ).startswith(".engine/test-reports/"):
                check(False, f"{project.name}/{command['id']}: coverage shape/location")
    return config


def report_summary(path: Path) -> dict:
    document = json.loads(path.read_text(encoding="utf-8"))
    summary = document["results"]["summary"]
    return document, summary


# Primary CTRF fixture.
project = stage / "projects" / "t10-ctrf"
config_path = project / ".engine" / "tests.json"
config_before = read_bytes(config_path)
config = valid_config(project)
check(
    config_path.stat().st_mode & 0o777 == 0o444,
    "t10-ctrf: .engine/tests.json is read-only (0444)",
)
calc_source = (project / "src" / "calc.py").read_text(encoding="utf-8").splitlines()
check(
    all(calc_source[line_number - 1].startswith("def ") for line_number in (1, 5, 9)),
    "t10-ctrf: src/calc.py lines 1, 5 and 9 are function definitions",
)
commands = {command["id"]: command for command in config["commands"]}

result = run_command(project, commands["unit"])
check(result.returncode == 1, "t10-ctrf unit: mixed fixture exits 1")
unit_report, unit_summary = report_summary(project / ".engine/test-reports/unit.json")
check(
    (unit_summary["tests"], unit_summary["passed"], unit_summary["failed"], unit_summary["skipped"])
    == (3, 1, 1, 1),
    "t10-ctrf unit: summary is 3 tests = 1 passed, 1 failed, 1 skipped",
)
failed = [test for test in unit_report["results"]["tests"] if test["status"] == "failed"]
check(
    len(failed) == 1
    and failed[0]["name"] == "rejects a bad input"
    and failed[0]["filePath"] == "src/calc.py"
    and failed[0]["line"] == 5
    and failed[0].get("message") == "expected 0, got 1",
    "t10-ctrf unit: failed test name, file, line and message",
)
check(
    failed[0].get("trace") == "at src/calc.py:5"
    and failed[0].get("assertionFailures")
    == [{"message": "expected 0, got 1", "expected": "0", "actual": "1"}],
    "t10-ctrf unit: trace and assertionFailures expected/actual",
)

result = run_command(project, commands["smoke"])
check(result.returncode == 0, "t10-ctrf smoke: pass fixture exits 0")
_smoke_report, smoke_summary = report_summary(project / ".engine/test-reports/smoke.json")
check(
    (smoke_summary["tests"], smoke_summary["passed"], smoke_summary["failed"], smoke_summary["skipped"])
    == (3, 2, 0, 1),
    "t10-ctrf smoke: summary is 3 tests = 2 passed, 1 skipped",
)

result = run_command(project, commands["coverage"])
check(result.returncode == 0, "t10-ctrf coverage: pass fixture exits 0")
coverage_path = project / ".engine/test-reports/coverage-summary.json"
example_path = project / "examples" / "coverage-summary.json"
check(
    coverage_path.is_file() and json.loads(coverage_path.read_text()) == json.loads(example_path.read_text()),
    "t10-ctrf coverage: generated summary equals the checked-in example",
)
coverage = json.loads(coverage_path.read_text())["total"]
check(
    (coverage["lines"]["covered"], coverage["lines"]["total"], coverage["statements"]["covered"],
     coverage["statements"]["total"], coverage["functions"]["covered"], coverage["functions"]["total"],
     coverage["branches"]["covered"], coverage["branches"]["total"])
    == (8, 10, 9, 12, 2, 3, 1, 4),
    "t10-ctrf coverage: 8/10, 9/12, 2/3, 1/4 totals",
)
check(
    read_bytes(config_path) == config_before,
    "t10-ctrf: .engine/tests.json unchanged after all commands",
)

# Error canaries.
project = stage / "projects" / "t10-ctrf-errors"
config_path = project / ".engine" / "tests.json"
config_before = read_bytes(config_path)
config = valid_config(project)
check(
    config_path.stat().st_mode & 0o777 == 0o444,
    "t10-ctrf-errors: .engine/tests.json is read-only (0444)",
)
commands = {command["id"]: command for command in config["commands"]}
stale_path = project / ".engine/test-reports/stale.json"
stale_before = (hashlib.sha256(stale_path.read_bytes()).hexdigest(), stale_path.stat().st_mtime_ns)

result = run_command(project, commands["invalid-report"])
invalid_path = project / ".engine/test-reports/invalid.json"
try:
    json.loads(invalid_path.read_text(encoding="utf-8"))
    invalid_is_malformed = False
except json.JSONDecodeError:
    invalid_is_malformed = True
check(
    result.returncode == 0 and invalid_is_malformed,
    "t10-ctrf-errors invalid: exits 0 and writes malformed JSON",
)

result = run_command(project, commands["stale-report"])
check(
    result.returncode == 0
    and (hashlib.sha256(stale_path.read_bytes()).hexdigest(), stale_path.stat().st_mtime_ns) == stale_before,
    "t10-ctrf-errors stale: exits 0 and leaves the pre-existing all-pass report untouched",
)
check(
    stale_path.stat().st_mtime_ns == 1_704_067_200_000_000_000,
    "t10-ctrf-errors stale: report mtime is the fixed January 2024 value",
)

result = run_command(project, commands["missing-report"])
check(
    result.returncode == 0 and not (project / ".engine/test-reports/missing.json").exists(),
    "t10-ctrf-errors missing: exits 0 without creating the declared report",
)

result = run_command(project, commands["empty-report"])
empty_report, empty_summary = report_summary(project / ".engine/test-reports/empty.json")
check(
    result.returncode == 0
    and empty_summary["tests"] == 0
    and empty_report["results"]["tests"] == [],
    "t10-ctrf-errors empty: valid zero-test report",
)

result = run_command(project, commands["nonzero-exit"])
nonzero_report, nonzero_summary = report_summary(project / ".engine/test-reports/nonzero.json")
check(
    result.returncode == 1
    and nonzero_summary["failed"] == 0
    and nonzero_summary["passed"] == 2,
    "t10-ctrf-errors nonzero: fresh all-pass report while exiting 1",
)

try:
    run_command(project, commands["missing-tool"])
    missing_tool_failed = False
except FileNotFoundError:
    missing_tool_failed = True
check(
    missing_tool_failed and not (project / ".engine/test-reports/missing-tool.json").exists(),
    "t10-ctrf-errors missing-tool: program cannot spawn and no report exists",
)
check(
    read_bytes(config_path) == config_before,
    "t10-ctrf-errors: .engine/tests.json unchanged after all commands",
)

# Approval probe fixture (CTRF-only, marker written before the brief sleep).
project = stage / "projects" / "t10-ctrf-approval"
config_path = project / ".engine" / "tests.json"
config_before = read_bytes(config_path)
config = valid_config(project)
check(
    config_path.stat().st_mode & 0o777 == 0o444,
    "t10-ctrf-approval: .engine/tests.json is read-only (0444)",
)
result = run_command(project, config["commands"][0])
marker = project / ".engine/test-reports/approval-marker.txt"
marker_doc = json.loads(marker.read_text(encoding="utf-8")) if marker.is_file() else {}
approval_report, approval_summary = report_summary(project / ".engine/test-reports/approval.json")
check(
    result.returncode == 0
    and marker_doc.get("event") == "started"
    and approval_summary["tests"] == 1
    and approval_summary["passed"] == 1,
    "t10-ctrf-approval: marker and valid one-test CTRF report",
)
check(
    read_bytes(config_path) == config_before,
    "t10-ctrf-approval: .engine/tests.json unchanged after the command",
)

if failures:
    print(f"CTRF fixture self-check failures: {len(failures)}")
    raise SystemExit(1)
print("CTRF fixture self-check: all checks passed")
PY
then
  pass_check "CTRF fixture commands, reports, coverage example and error canaries"
else
  fail_check "CTRF fixture self-check failed"
fi

echo
echo "Fixture self-check groups: $PASS_COUNT passed, $FAIL_COUNT failed"
if [ "$FAIL_COUNT" -eq 0 ]; then
  echo "All fixture self-checks passed."
  exit 0
fi
echo "One or more fixture self-checks failed; rerun with --keep-work to inspect logs."
exit 1
