#!/usr/bin/env python3
"""Minimal scripted OpenAI-compatible endpoint for Task 9 approval checks.

It alternates between:

1. an assistant message containing a fenced `engine-tool` block that calls
   `run_tests` with the configured arguments, and
2. a final assistant message after the tool result.

It does not use a real model, does not mount or read projects, and makes no
outbound network calls. Bind it to loopback and point a fresh disposable app's
"open_ai_compatible" provider at it. Start a fresh stub (or POST /reset) for
each approval case so a consumed sequence cannot leak into the next case.
Request headers, including any Authorization value, are never logged.
"""

from __future__ import annotations

import argparse
import json
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

DEFAULT_TOOL_NAME = "run_tests"
DEFAULT_TOOL_ARGS = {
    "provider_id": "vitest",
    "root_id": "vitest",
    "profile_id": "run",
    "scope": {"type": "all"},
}
DEFAULT_FINAL_TEXT = (
    "I requested the test run through run_tests. The tool result above is "
    "authoritative: a denied or not-started result means no tests ran, and "
    "only the returned state and the Test Results panel decide pass or fail."
)


def tool_message(prose: str, tool: str, arguments: dict) -> str:
    block = json.dumps({"tool": tool, "arguments": arguments}, separators=(",", ":"))
    return f"{prose}\n```engine-tool\n{block}\n```"


class StubState:
    def __init__(
        self,
        tool_name: str,
        tool_args: dict,
        final_text: str,
        log_path: Path | None,
        requests_path: Path | None,
    ) -> None:
        self.tool_name = tool_name
        self.tool_args = tool_args
        self.final_text = final_text
        self.log_path = log_path
        self.requests_path = requests_path
        self._lock = threading.Lock()
        self._turn = 0

    def next_turn(self) -> int:
        with self._lock:
            self._turn += 1
            return self._turn

    def reset(self) -> None:
        with self._lock:
            self._turn = 0

    def answer_for(self, turn: int) -> str:
        if turn % 2 == 1:
            return tool_message(
                "I will run the project tests through the Test Explorer service.",
                self.tool_name,
                self.tool_args,
            )
        return self.final_text

    def log(self, line: str) -> None:
        if self.log_path is None:
            print(line, flush=True)
            return
        self.log_path.parent.mkdir(parents=True, exist_ok=True)
        with self.log_path.open("a", encoding="utf-8") as handle:
            handle.write(line + "\n")

    def log_request(self, parsed: object, raw: bytes) -> None:
        if self.requests_path is None:
            return
        self.requests_path.parent.mkdir(parents=True, exist_ok=True)
        record = parsed if parsed is not None else {"raw": raw.decode("utf-8", "replace")}
        with self.requests_path.open("a", encoding="utf-8") as handle:
            handle.write(json.dumps(record, ensure_ascii=False) + "\n")


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server: "StubServer"

    def log_message(self, fmt: str, *args: object) -> None:
        # Silence the default stderr access log; the stub writes its own file.
        return

    def _send_json(self, status: int, document: object) -> None:
        payload = json.dumps(document).encode("utf-8")
        self.send_response(status)
        self.send_header("content-type", "application/json")
        self.send_header("content-length", str(len(payload)))
        self.send_header("connection", "close")
        self.end_headers()
        self.wfile.write(payload)

    def _send_sse(self, answer: str) -> None:
        event = json.dumps({"choices": [{"delta": {"content": answer}}]})
        payload = f"data: {event}\n\ndata: [DONE]\n\n".encode("utf-8")
        self.send_response(200)
        self.send_header("content-type", "text/event-stream")
        self.send_header("content-length", str(len(payload)))
        self.send_header("connection", "close")
        self.end_headers()
        self.wfile.write(payload)

    def do_POST(self) -> None:
        path = self.path.rstrip("/")
        state = self.server.state

        if path == "/reset":
            state.reset()
            state.log(f"{time.time()} POST /reset")
            self._send_json(200, {"ok": True, "reset": True})
            return

        if path not in ("/chat/completions", "/v1/chat/completions"):
            self._send_json(404, {"error": "not found"})
            return

        length = int(self.headers.get("content-length", "0"))
        raw = self.rfile.read(length)
        try:
            parsed = json.loads(raw.decode("utf-8"))
        except Exception:
            parsed = None
        state.log_request(parsed, raw)

        turn = state.next_turn()
        answer = state.answer_for(turn)
        kind = "tool_call" if turn % 2 == 1 else "final"
        state.log(f"{time.time()} POST {self.path} turn={turn} kind={kind}")
        self._send_sse(answer)

    def do_GET(self) -> None:
        path = self.path.rstrip("/")
        if path in ("/models", "/v1/models"):
            self._send_json(
                200,
                {"data": [{"id": "scripted-model", "object": "model"}]},
            )
            return
        if path == "/health":
            self._send_json(200, {"ok": True})
            return
        self._send_json(404, {"error": "not found"})


class StubServer(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = True

    def __init__(self, address: tuple[str, int], state: StubState) -> None:
        super().__init__(address, Handler)
        self.state = state


def load_tool_args(path: str | None) -> dict:
    if path is None:
        return dict(DEFAULT_TOOL_ARGS)
    document = json.loads(Path(path).read_text(encoding="utf-8"))
    if not isinstance(document, dict):
        raise SystemExit("tool-args file must contain a JSON object")
    return document


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--host", default="127.0.0.1", help="bind address (loopback only by default)")
    parser.add_argument("--port", type=int, default=18094)
    parser.add_argument("--tool-name", default=DEFAULT_TOOL_NAME)
    parser.add_argument(
        "--tool-args-file",
        help="JSON object with run_tests arguments; defaults to a Vitest all-scope run",
    )
    parser.add_argument("--final-text", default=DEFAULT_FINAL_TEXT)
    parser.add_argument("--log", help="optional per-request summary log path")
    parser.add_argument("--requests", help="optional JSONL path for request bodies (no headers)")
    args = parser.parse_args()

    if args.host not in ("127.0.0.1", "localhost", "::1"):
        raise SystemExit("bind only to loopback for these isolated checks")

    state = StubState(
        tool_name=args.tool_name,
        tool_args=load_tool_args(args.tool_args_file),
        final_text=args.final_text,
        log_path=Path(args.log) if args.log else None,
        requests_path=Path(args.requests) if args.requests else None,
    )
    server = StubServer((args.host, args.port), state)
    print(
        f"agent stub listening on http://{args.host}:{args.port} "
        f"(tool={args.tool_name}); sequences alternate tool-call/final",
        flush=True,
    )
    try:
        server.serve_forever()
    except KeyboardInterrupt:
        pass
    finally:
        server.server_close()
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
