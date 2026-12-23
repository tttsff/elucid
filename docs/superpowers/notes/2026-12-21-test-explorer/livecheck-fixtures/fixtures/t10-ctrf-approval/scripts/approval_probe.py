#!/usr/bin/env python3
"""Fake test command for Task 9 approval checks.

On start it writes a marker file, then sleeps briefly, then writes a valid CTRF
0.3 report and exits 0. If an approval is denied, the Engine must never start
this program: no marker file, no report, no test Action. Edit the args only in a
disposable copy if a marker outside the project is wanted.
"""

from __future__ import annotations

import argparse
import json
import os
import time
from pathlib import Path

SPEC_VERSION = "0.3.0"
TOOL_NAME = "t10 approval probe"
TOOL_VERSION = "1.0.0"


def now_ms() -> int:
    return time.time_ns() // 1_000_000


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--report", required=True)
    parser.add_argument("--marker", required=True)
    parser.add_argument("--sleep", type=float, default=0.0)
    args = parser.parse_args()

    started = now_ms()
    marker = Path(args.marker)
    marker.parent.mkdir(parents=True, exist_ok=True)
    marker.write_text(
        json.dumps(
            {
                "event": "started",
                "pid": os.getpid(),
                "startedAtMs": started,
            }
        )
        + "\n",
        encoding="utf-8",
    )
    print("APPROVAL_PROBE_STARTED", flush=True)

    if args.sleep > 0:
        time.sleep(args.sleep)

    stopped = max(now_ms(), started)
    report = {
        "reportFormat": "CTRF",
        "specVersion": SPEC_VERSION,
        "results": {
            "tool": {"name": TOOL_NAME, "version": TOOL_VERSION},
            "summary": {
                "tests": 1,
                "passed": 1,
                "failed": 0,
                "skipped": 0,
                "pending": 0,
                "other": 0,
                "start": started,
                "stop": stopped,
            },
            "tests": [
                {
                    "name": "approval probe passes",
                    "status": "passed",
                    "duration": max(1, stopped - started),
                    "suite": ["approval"],
                }
            ],
        },
    }
    report_path = Path(args.report)
    report_path.parent.mkdir(parents=True, exist_ok=True)
    report_path.write_text(json.dumps(report, indent=2) + "\n", encoding="utf-8")
    print("APPROVAL_PROBE_FINISHED", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
