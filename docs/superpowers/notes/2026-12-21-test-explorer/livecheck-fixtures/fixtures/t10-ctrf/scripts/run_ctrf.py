#!/usr/bin/env python3
"""Write a valid CTRF 0.3 report (and optionally an Istanbul json-summary).

Used by the phase 2B Task 10 `t10-ctrf` fixture. Standard library only, no
network access. The report path and optional coverage path are supplied by the
project's read-only .engine/tests.json command.
"""

from __future__ import annotations

import argparse
import json
import time
from pathlib import Path

SPEC_VERSION = "0.3.0"
TOOL_NAME = "t10-ctrf fixture"
TOOL_VERSION = "1.0.0"

# Keys used by the Task 4 CTRF parser. Keep only known 0.3.0 fields.
PASS_TESTS = [
    {
        "name": "smoke starts",
        "status": "passed",
        "duration": 5,
        "suite": ["smoke"],
        "filePath": "src/calc.py",
        "line": 1,
    },
    {
        "name": "smoke responds",
        "status": "passed",
        "duration": 3,
        "suite": ["smoke"],
        "filePath": "src/calc.py",
        "line": 5,
    },
    {
        "name": "skipped for later",
        "status": "skipped",
        "duration": 0,
        "suite": ["smoke"],
        "filePath": "src/calc.py",
        "line": 9,
    },
]

MIXED_TESTS = [
    {
        "name": "adds two numbers",
        "status": "passed",
        "duration": 12,
        "suite": ["calculator"],
        "filePath": "src/calc.py",
        "line": 1,
    },
    {
        "name": "rejects a bad input",
        "status": "failed",
        "duration": 2,
        "suite": ["calculator"],
        "filePath": "src/calc.py",
        "line": 5,
        "message": "expected 0, got 1",
        "trace": "at src/calc.py:5",
        "assertionFailures": [
            {"message": "expected 0, got 1", "expected": "0", "actual": "1"}
        ],
    },
    {
        "name": "skipped for later",
        "status": "skipped",
        "duration": 0,
        "suite": ["calculator"],
        "filePath": "src/calc.py",
        "line": 9,
    },
]

# Illustrative Istanbul json-summary total; the Task 4 parser ignores pct and
# skipped and computes basis points from covered/total (functions = 6666 bps).
COVERAGE_SUMMARY = {
    "total": {
        "lines": {"total": 10, "covered": 8, "skipped": 0, "pct": 80},
        "statements": {"total": 12, "covered": 9, "skipped": 0, "pct": 75},
        "functions": {"total": 3, "covered": 2, "skipped": 0, "pct": 66.67},
        "branches": {"total": 4, "covered": 1, "skipped": 0, "pct": 25},
    }
}


def now_ms() -> int:
    return time.time_ns() // 1_000_000


def build_report(tests: list[dict]) -> dict:
    counts = {
        "passed": sum(1 for test in tests if test["status"] == "passed"),
        "failed": sum(1 for test in tests if test["status"] == "failed"),
        "skipped": sum(1 for test in tests if test["status"] == "skipped"),
        "pending": sum(1 for test in tests if test["status"] == "pending"),
        "other": sum(1 for test in tests if test["status"] == "other"),
    }
    start = now_ms()
    stop = start + max(sum(int(test["duration"]) for test in tests), 1)
    return {
        "reportFormat": "CTRF",
        "specVersion": SPEC_VERSION,
        "results": {
            "tool": {"name": TOOL_NAME, "version": TOOL_VERSION},
            "summary": {
                "tests": len(tests),
                "passed": counts["passed"],
                "failed": counts["failed"],
                "skipped": counts["skipped"],
                "pending": counts["pending"],
                "other": counts["other"],
                "start": start,
                "stop": stop,
            },
            "tests": tests,
        },
    }


def write_json(path: Path, document: dict) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(json.dumps(document, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--mode", choices=["pass", "mixed"], required=True)
    parser.add_argument("--report", required=True, help="CTRF report path")
    parser.add_argument("--coverage", help="optional Istanbul json-summary path")
    args = parser.parse_args()

    tests = MIXED_TESTS if args.mode == "mixed" else PASS_TESTS
    report = build_report(tests)
    report_path = Path(args.report)
    write_json(report_path, report)

    if args.coverage:
        write_json(Path(args.coverage), COVERAGE_SUMMARY)

    summary = report["results"]["summary"]
    print(
        "t10-ctrf: wrote {path} ({tests} tests: {passed} passed, {failed} failed, "
        "{skipped} skipped)".format(
            path=report_path,
            tests=summary["tests"],
            passed=summary["passed"],
            failed=summary["failed"],
            skipped=summary["skipped"],
        )
    )
    return 1 if summary["failed"] else 0


if __name__ == "__main__":
    raise SystemExit(main())
