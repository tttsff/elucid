#!/usr/bin/env python3
"""Deliberately misbehaving CTRF commands for the t10-ctrf-errors fixture.

These commands exist to prove that a run whose configured command succeeds or
fails without yielding a fresh, valid, non-empty report is never displayed as a
pass. Nothing here touches .engine/tests.json. Standard library only, no
network access.
"""

from __future__ import annotations

import argparse
import json
import time
from pathlib import Path

SPEC_VERSION = "0.3.0"
TOOL_NAME = "t10-ctrf-errors canary"
TOOL_VERSION = "1.0.0"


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


def all_pass_tests() -> list[dict]:
    return [
        {
            "name": "canary pass one",
            "status": "passed",
            "duration": 4,
            "suite": ["canary"],
        },
        {
            "name": "canary pass two",
            "status": "passed",
            "duration": 6,
            "suite": ["canary"],
        },
    ]


def write_text(path: Path, text: str) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(text, encoding="utf-8")


def write_report(path: Path, tests: list[dict]) -> None:
    document = build_report(tests)
    write_text(path, json.dumps(document, indent=2) + "\n")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument(
        "--kind",
        choices=["invalid", "stale", "missing", "empty", "nonzero"],
        required=True,
    )
    parser.add_argument("--report", required=True)
    args = parser.parse_args()
    report = Path(args.report)

    if args.kind == "invalid":
        # Malformed JSON (truncated object), exit 0.
        write_text(report, '{"reportFormat": "CTRF", "specVersion": "0.3.0", "results": ')
        print("canary invalid: wrote malformed JSON and exited 0")
        return 0

    if args.kind == "stale":
        # Intentionally do not touch the pre-existing all-pass report.
        print("canary stale: exited 0 without modifying the declared report")
        return 0

    if args.kind == "missing":
        # Intentionally do not create the declared report.
        print("canary missing: exited 0 without writing the declared report")
        return 0

    if args.kind == "empty":
        # Valid CTRF with no tests and a zero summary.
        write_report(report, [])
        print("canary empty: wrote a valid report with zero tests and exited 0")
        return 0

    # nonzero: write a fresh all-pass report, then exit non-zero.
    write_report(report, all_pass_tests())
    print("canary nonzero: wrote a fresh all-pass report and exited 1")
    return 1


if __name__ == "__main__":
    raise SystemExit(main())
