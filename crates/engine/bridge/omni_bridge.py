#!/usr/bin/env python3
"""OpenAI-compatible bridge for llama.cpp-omni (MiniCPM-o 5.5).

The omni engine (llama-omni-server) speaks its own WebSocket protocol on
/backend with turn-based sessions that accept OpenAI-style `messages` content
parts (text, image_url, audio). Elucid talks OpenAI-compatible HTTP, so this
process exposes the endpoints Elucid uses:

  GET  /health
  GET  /v1/models
  POST /v1/chat/completions      (text + image_url + input_audio; stream or not)
  POST /v1/audio/transcriptions  (multipart file=voice.wav -> {"text": ...})
  POST /v1/audio/speech          ({"input": "..."} -> audio/wav, 24 kHz)

Only the Python standard library is used. One request is served at a time,
which matches the single-session omni engine.
"""

from __future__ import annotations

import argparse
import array
import base64
import hashlib
import json
import math
import os
import re
import signal
import socket
import struct
import subprocess
import sys
import threading
import time
import urllib.error
import urllib.parse
import urllib.request
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

MODEL_ID = "minicpm-o-5.5"
TTS_SAMPLE_RATE = 24000
STT_SAMPLE_RATE = 16000

OMNI_URL = os.environ.get("OMNI_URL", "http://127.0.0.1:19095")
# Optional local speech.cpp (Qwen3-ASR) endpoint used for accurate STT when it
# is running; the MiniCPM-o audio model is the fallback.
STT_URL = os.environ.get("ELUCID_OMNI_STT_URL", "http://127.0.0.1:8099/v1")
LOCK = threading.Lock()
OMNI_ENGINE_PROC = None  # subprocess.Popen when the bridge supervises the engine


# ---------------------------------------------------------------------------
# Minimal RFC 6455 WebSocket client (stdlib only)
# ---------------------------------------------------------------------------


class WSClosed(Exception):
    pass


class WS:
    def __init__(self, url: str, timeout: float = 900.0):
        parsed = urllib.parse.urlparse(url)
        host = parsed.hostname or "127.0.0.1"
        port = parsed.port or (443 if parsed.scheme in ("wss", "https") else 80)
        path = parsed.path or "/"
        if parsed.query:
            path += "?" + parsed.query
        self.sock = socket.create_connection((host, port), timeout=timeout)
        self.sock.settimeout(timeout)
        self.buffer = bytearray()
        key = base64.b64encode(os.urandom(16)).decode("ascii")
        request = (
            f"GET {path} HTTP/1.1\r\n"
            f"Host: {host}:{port}\r\n"
            "Upgrade: websocket\r\n"
            "Connection: Upgrade\r\n"
            f"Sec-WebSocket-Key: {key}\r\n"
            "Sec-WebSocket-Version: 13\r\n"
            "\r\n"
        )
        self.sock.sendall(request.encode("ascii"))
        header = self._read_until(b"\r\n\r\n")
        first = header.split(b"\r\n", 1)[0]
        if b" 101 " not in first and not first.endswith(b" 101"):
            raise WSClosed(f"websocket handshake failed: {first.decode('latin1', 'replace')}")

    def _read_until(self, marker: bytes) -> bytes:
        while marker not in self.buffer:
            chunk = self.sock.recv(65536)
            if not chunk:
                raise WSClosed("connection closed during handshake")
            self.buffer.extend(chunk)
        index = self.buffer.index(marker) + len(marker)
        data = bytes(self.buffer[:index])
        del self.buffer[:index]
        return data

    def _read_exact(self, size: int) -> bytes:
        while len(self.buffer) < size:
            chunk = self.sock.recv(max(65536, size - len(self.buffer)))
            if not chunk:
                raise WSClosed("connection closed")
            self.buffer.extend(chunk)
        data = bytes(self.buffer[:size])
        del self.buffer[:size]
        return data

    def _send_frame(self, opcode: int, payload: bytes) -> None:
        length = len(payload)
        header = bytearray([0x80 | opcode])
        if length < 126:
            header.append(0x80 | length)
        elif length < 65536:
            header.append(0x80 | 126)
            header.extend(struct.pack(">H", length))
        else:
            header.append(0x80 | 127)
            header.extend(struct.pack(">Q", length))
        mask = os.urandom(4)
        header.extend(mask)
        # One big XOR: a loop over the bytes of a screenshot takes longer than
        # sending them.
        key = (mask * (length // 4 + 1))[:length]
        masked = (int.from_bytes(payload, "little") ^ int.from_bytes(key, "little")).to_bytes(
            length, "little"
        )
        self.sock.sendall(bytes(header) + masked)

    def send_text(self, text: str) -> None:
        self._send_frame(0x1, text.encode("utf-8"))

    def recv_text(self) -> str:
        parts = bytearray()
        while True:
            head = self._read_exact(2)
            fin = bool(head[0] & 0x80)
            opcode = head[0] & 0x0F
            masked = bool(head[1] & 0x80)
            length = head[1] & 0x7F
            if length == 126:
                length = struct.unpack(">H", self._read_exact(2))[0]
            elif length == 127:
                length = struct.unpack(">Q", self._read_exact(8))[0]
            mask = self._read_exact(4) if masked else None
            payload = self._read_exact(length) if length else b""
            if mask is not None:
                payload = bytes(b ^ mask[i & 3] for i, b in enumerate(payload))
            if opcode == 0x9:  # ping
                self._send_frame(0xA, payload)
                continue
            if opcode == 0xA:  # pong
                continue
            if opcode == 0x8:  # close
                raise WSClosed("server closed the websocket")
            if opcode in (0x1, 0x2):
                parts = bytearray(payload)
                if fin:
                    return bytes(parts).decode("utf-8", "replace")
            elif opcode == 0x0:
                parts.extend(payload)
                if fin:
                    return bytes(parts).decode("utf-8", "replace")

    def close(self) -> None:
        try:
            self._send_frame(0x8, b"")
        except Exception:
            pass
        try:
            self.sock.close()
        except Exception:
            pass


# ---------------------------------------------------------------------------
# Audio helpers (stdlib only; audioop is gone in Python 3.13+)
# ---------------------------------------------------------------------------


def _parse_wav(data: bytes):
    """Return (sample_rate, channels, samples: list[float] in [-1, 1])."""
    if len(data) < 12 or data[:4] != b"RIFF" or data[8:12] != b"WAVE":
        raise ValueError("not a WAV file")
    offset = 12
    fmt = None
    pcm = None
    while offset + 8 <= len(data):
        chunk_id = data[offset : offset + 4]
        chunk_size = struct.unpack("<I", data[offset + 4 : offset + 8])[0]
        body = data[offset + 8 : offset + 8 + chunk_size]
        if chunk_id == b"fmt ":
            audio_format, channels, rate, _byte_rate, _align, bits = struct.unpack(
                "<HHIIHH", body[:16]
            )
            fmt = (audio_format, channels, rate, bits)
        elif chunk_id == b"data":
            pcm = body
        offset += 8 + chunk_size + (chunk_size & 1)
    if fmt is None or pcm is None:
        raise ValueError("WAV missing fmt or data chunk")
    audio_format, channels, rate, bits = fmt
    samples: list[float] = []
    if audio_format == 1:
        if bits == 16:
            raw = array.array("h")
            raw.frombytes(pcm[: len(pcm) - (len(pcm) % 2)])
            samples = [v / 32768.0 for v in raw]
        elif bits == 24:
            count = len(pcm) // 3
            for i in range(count):
                b = pcm[i * 3 : i * 3 + 3]
                v = int.from_bytes(b, "little", signed=True)
                samples.append(v / 8388608.0)
        elif bits == 32:
            raw = array.array("i")
            raw.frombytes(pcm[: len(pcm) - (len(pcm) % 4)])
            samples = [v / 2147483648.0 for v in raw]
        elif bits == 8:
            samples = [(b - 128) / 128.0 for b in pcm]
        else:
            raise ValueError(f"unsupported WAV bit depth: {bits}")
    elif audio_format == 3:  # IEEE float
        raw = array.array("f")
        raw.frombytes(pcm[: len(pcm) - (len(pcm) % 4)])
        samples = list(raw)
    else:
        raise ValueError(f"unsupported WAV format: {audio_format}")
    return rate, channels, samples


def _wav_float32_extensible(data: bytes):
    """Handle WAVE_FORMAT_EXTENSIBLE PCM/float sub-formats."""
    if len(data) < 12 or data[:4] != b"RIFF" or data[8:12] != b"WAVE":
        raise ValueError("not a WAV file")
    offset = 12
    fmt_body = None
    pcm = None
    while offset + 8 <= len(data):
        chunk_id = data[offset : offset + 4]
        chunk_size = struct.unpack("<I", data[offset + 4 : offset + 8])[0]
        body = data[offset + 8 : offset + 8 + chunk_size]
        if chunk_id == b"fmt ":
            fmt_body = body
        elif chunk_id == b"data":
            pcm = body
        offset += 8 + chunk_size + (chunk_size & 1)
    if fmt_body is None or pcm is None:
        raise ValueError("WAV missing fmt or data chunk")
    audio_format, channels, rate, _byte_rate, _align, bits = struct.unpack(
        "<HHIIHH", fmt_body[:16]
    )
    if audio_format == 0xFFFE and len(fmt_body) >= 40:
        audio_format = struct.unpack("<H", fmt_body[24:26])[0]
    if audio_format == 1 and bits == 16:
        raw = array.array("h")
        raw.frombytes(pcm[: len(pcm) - (len(pcm) % 2)])
        return rate, channels, [v / 32768.0 for v in raw]
    if audio_format == 3 and bits == 32:
        raw = array.array("f")
        raw.frombytes(pcm[: len(pcm) - (len(pcm) % 4)])
        return rate, channels, list(raw)
    if audio_format == 1 and bits == 24:
        count = len(pcm) // 3
        out = []
        for i in range(count):
            out.append(int.from_bytes(pcm[i * 3 : i * 3 + 3], "little", signed=True) / 8388608.0)
        return rate, channels, out
    if audio_format == 1 and bits == 32:
        raw = array.array("i")
        raw.frombytes(pcm[: len(pcm) - (len(pcm) % 4)])
        return rate, channels, [v / 2147483648.0 for v in raw]
    raise ValueError(f"unsupported WAV: format={audio_format} bits={bits}")


def decode_wav_to_16k_mono(wav_bytes: bytes) -> list:
    """Decode WAV bytes to mono float samples at 16 kHz."""
    try:
        rate, channels, samples = _wav_float32_extensible(wav_bytes)
    except Exception:
        rate, channels, samples = _parse_wav(wav_bytes)
    if channels > 1:
        mono = []
        for i in range(0, len(samples) - channels + 1, channels):
            mono.append(sum(samples[i : i + channels]) / channels)
        samples = mono
    if rate != STT_SAMPLE_RATE and samples:
        ratio = rate / STT_SAMPLE_RATE
        out_len = int(len(samples) / ratio)
        resampled = [0.0] * out_len
        for i in range(out_len):
            pos = i * ratio
            left = int(pos)
            frac = pos - left
            right = min(left + 1, len(samples) - 1)
            resampled[i] = samples[left] * (1 - frac) + samples[right] * frac
        samples = resampled
    return samples


def samples_to_f32_b64(samples: list) -> str:
    pcm = array.array("f", samples)
    if sys.byteorder != "little":
        pcm.byteswap()
    return base64.b64encode(pcm.tobytes()).decode("ascii")


def wav_to_pcm16k_mono_f32_b64(wav_bytes: bytes) -> str:
    return samples_to_f32_b64(decode_wav_to_16k_mono(wav_bytes))


def pcm_f32_b64_to_wav(b64: str, sample_rate: int = TTS_SAMPLE_RATE) -> bytes:
    raw = base64.b64decode(b64)
    pcm = array.array("f")
    pcm.frombytes(raw[: len(raw) - (len(raw) % 4)])
    if sys.byteorder != "little":
        pcm.byteswap()
    pcm16 = array.array("h")
    for value in pcm:
        if value > 1.0:
            value = 1.0
        elif value < -1.0:
            value = -1.0
        pcm16.append(int(value * 32767.0))
    if sys.byteorder != "little":
        pcm16.byteswap()
    data = pcm16.tobytes()
    header = b"RIFF" + struct.pack("<I", 36 + len(data)) + b"WAVE"
    header += b"fmt " + struct.pack("<IHHIIHH", 16, 1, 1, sample_rate, sample_rate * 2, 2, 16)
    header += b"data" + struct.pack("<I", len(data))
    return header + data


# ---------------------------------------------------------------------------
# Omni-engine turn
# ---------------------------------------------------------------------------


def _ws_url() -> str:
    base = OMNI_URL.rstrip("/")
    if base.startswith("http://"):
        base = "ws://" + base[len("http://") :]
    elif base.startswith("https://"):
        base = "wss://" + base[len("https://") :]
    if not base.endswith("/backend"):
        base = base + "/backend"
    return base


def _normalize_messages(messages: list) -> list:
    out = []
    for message in messages:
        role = message.get("role", "user")
        content = message.get("content")
        if isinstance(content, str):
            out.append({"role": role, "content": content})
            continue
        if not isinstance(content, list):
            out.append({"role": role, "content": "" if content is None else str(content)})
            continue
        parts = []
        for part in content:
            if not isinstance(part, dict):
                continue
            ptype = part.get("type")
            if ptype == "text":
                parts.append({"type": "text", "text": str(part.get("text", ""))})
            elif ptype == "image_url":
                iu = part.get("image_url")
                if isinstance(iu, dict):
                    url = iu.get("url", "")
                else:
                    url = str(iu or "")
                if url:
                    parts.append({"type": "image_url", "image_url": {"url": url}})
            elif ptype in ("image", "audio"):
                parts.append(part)
            elif ptype == "input_audio":
                ia = part.get("input_audio") or {}
                data = ia.get("data") or ia.get("audio") or ""
                if not data:
                    continue
                try:
                    raw = base64.b64decode(data)
                    if raw[:4] == b"RIFF":
                        pcm_b64 = wav_to_pcm16k_mono_f32_b64(raw)
                    else:
                        # Already raw float32 PCM base64.
                        pcm_b64 = data
                except Exception as error:  # noqa: BLE001
                    raise ValueError(f"invalid input_audio: {error}")
                parts.append({"type": "audio", "data": pcm_b64})
            else:
                parts.append(part)
        out.append({"role": role, "content": parts})
    return out


def _cancel_session(ws: WS, session_id: str) -> None:
    """Make the engine drop a turn nobody waits for any more.

    Closing the socket is not enough: the engine writes the answer to its end
    first, for up to a minute, and turns every new session away meanwhile. Its
    close endpoint stops at the next token, provided that somebody reads the
    socket until it says goodbye.
    """

    def ask() -> None:
        try:
            request = urllib.request.Request(
                f"{OMNI_URL.rstrip('/')}/sessions/{session_id}/close",
                data=b"{}",
                headers={"Content-Type": "application/json"},
            )
            urllib.request.urlopen(request, timeout=30).close()
        except Exception as error:  # noqa: BLE001
            sys.stderr.write(f"[bridge] could not stop the turn: {error}\n")

    asking = threading.Thread(target=ask, daemon=True)
    asking.start()
    try:
        ws.sock.settimeout(10)
        while json.loads(ws.recv_text()).get("type") != "session.closed":
            pass
    except Exception:  # noqa: BLE001
        pass
    ws.close()
    asking.join(timeout=10)


class EngineBusy(RuntimeError):
    pass


def omni_turn(*args, **kwargs) -> dict:
    """One turn, tried again while the engine still lets go of the last one."""
    deadline = time.time() + 8
    while True:
        try:
            return _omni_turn(*args, **kwargs)
        except EngineBusy:
            if time.time() > deadline:
                raise
            time.sleep(0.05)


def _omni_turn(
    messages: list,
    max_new_tokens: int = 1024,
    use_tts: bool = False,
    stream: bool = False,
    on_text=None,
    temperature: float | None = None,
) -> dict:
    """Run one turn-based session on the omni engine. Returns text/audio/finish."""
    ws = WS(_ws_url())
    text_parts: list[str] = []
    audio_parts: list[str] = []
    done_text = ""
    done_audio = ""
    running = ""
    try:
        init_payload = {"mode": "turn_based", "use_tts": True}
        if temperature is not None:
            init_payload["config"] = {"temperature": temperature}
        ws.send_text(json.dumps({"type": "session.init", "payload": init_payload}))

        # Wait for session.created
        created = None
        deadline = time.time() + 300
        while time.time() < deadline:
            event = json.loads(ws.recv_text())
            etype = event.get("type")
            if etype == "session.created":
                created = event
                break
            if etype == "session.closed":
                refused = EngineBusy if event.get("reason") == "session_limit_reached" else RuntimeError
                raise refused(
                    f"omni session rejected: {event.get('reason')} {event.get('diagnostic') or event.get('message') or ''}"
                )
            # ignore queue/heartbeat events
        if created is None:
            raise RuntimeError("omni session did not start")

        append = {
            "type": "input.append",
            "input": {
                "input_id": "req-1",
                "messages": messages,
                "streaming": bool(stream),
                "generation": {"max_new_tokens": max_new_tokens, "length_penalty": 1.1},
                "use_tts_template": bool(use_tts),
                "enable_thinking": False,
            },
        }
        ws.send_text(json.dumps(append))
        running = str(created.get("session_id") or "")

        while True:
            event = json.loads(ws.recv_text())
            etype = event.get("type")
            if etype == "response.output.delta":
                kind = event.get("kind")
                if kind == "text":
                    delta = event.get("text", "")
                    if delta:
                        text_parts.append(delta)
                        if on_text:
                            on_text(delta)
                elif kind == "audio":
                    audio = event.get("audio", "")
                    if audio:
                        audio_parts.append(audio)
                elif kind == "listen":
                    pass
            elif etype == "response.done":
                running = ""
                done_text = event.get("text") or ""
                done_audio = event.get("audio") or ""
                break
            elif etype == "session.closed" or etype == "error":
                running = ""
                raise RuntimeError(
                    f"omni session failed: {event.get('reason') or event.get('error') or event}"
                )
        try:
            ws.send_text(json.dumps({"type": "session.close"}))
            ws.sock.settimeout(5)
            while True:
                event = json.loads(ws.recv_text())
                if event.get("type") == "session.closed":
                    break
        except Exception:
            pass
        return {
            "text": done_text or "".join(text_parts),
            "audio": done_audio or "".join(audio_parts),
            "session_id": created.get("session_id", ""),
        }
    finally:
        # Still running here means that the client has gone.
        if running:
            _cancel_session(ws, running)
        else:
            ws.close()


def split_speech_text(text: str, max_chars: int = 240) -> list:
    """Split text into speakable chunks so long passages are never cut off.

    The omni TTS turn re-reads the whole text through one token budget, so a
    long reply used to be truncated. Sentence-sized chunks (<= max_chars) are
    synthesised one after another and joined with a short pause instead.
    """
    text = " ".join(str(text or "").split())
    if not text:
        return []
    if len(text) <= max_chars:
        return [text]
    sentences: list[str] = []
    start = 0
    for match in re.finditer(r"[.!?\u2026\u3002\uff01\uff1f]+[\"'\u201d\u2019)\]]*(?=\s|$)", text):
        end = match.end()
        if end > start and text[start:end].strip():
            sentences.append(text[start:end].strip())
            start = end
    tail = text[start:].strip()
    if tail:
        sentences.append(tail)
    chunks: list[str] = []
    for sentence in sentences:
        piece = sentence
        while len(piece) > max_chars:
            window = piece[: max_chars + 1]
            cut = -1
            for sep in [", ", "; ", ": ", " \u2014 ", " - ", " \u2013 ", "\uff0c", "\u3001"]:
                index = window.rfind(sep)
                if index >= 0 and index + len(sep) > cut:
                    cut = index + len(sep)
            if cut <= 0:
                index = window.rfind(" ")
                cut = index + 1 if index > 0 else max_chars
            head = piece[:cut].strip()
            if head:
                chunks.append(head)
            piece = piece[cut:].strip()
        if piece:
            chunks.append(piece)
    merged: list[str] = []
    for chunk in chunks:
        if merged and len(merged[-1]) + 1 + len(chunk) <= max_chars:
            merged[-1] = merged[-1] + " " + chunk
        else:
            merged.append(chunk)
    return merged or [text[:max_chars]]


def _sentence_candidates(text: str) -> list:
    trimmed = text.rstrip()
    if re.search(r"[.!?\u2026\u3002\uff01\uff1f:;][\"')]*$", trimmed):
        return [trimmed, trimmed + "."]
    return [trimmed, trimmed + "."]


def speak_chunk(spoken: str) -> str:
    """Synthesise one short text chunk; returns base64 float32 PCM or ""."""
    candidates = _sentence_candidates(spoken)
    result: dict = {}
    for attempt in range(3):
        text = candidates[min(attempt, len(candidates) - 1)]
        messages = [
            {
                "role": "user",
                "content": (
                    "Read the following text aloud verbatim, in a natural voice, without adding, "
                    "removing or changing any words:\n" + text
                ),
            }
        ]
        result = omni_turn(messages, max_new_tokens=1024, use_tts=True, stream=False)
        if result.get("audio"):
            return result["audio"]
    return ""


def _decode_audio_b64(audio_b64: str) -> list:
    raw = base64.b64decode(audio_b64)
    pcm = array.array("f")
    pcm.frombytes(raw[: len(raw) - (len(raw) % 4)])
    if sys.byteorder != "little":
        pcm.byteswap()
    return list(pcm)


def join_speech_chunks(audio_parts: list) -> bytes:
    """Join base64 float PCM chunks into one 24 kHz WAV with short pauses."""
    if len(audio_parts) == 1:
        return pcm_f32_b64_to_wav(audio_parts[0])
    gap = [0.0] * int(TTS_SAMPLE_RATE * 0.14)
    samples: list = []
    for part in audio_parts:
        chunk = _decode_audio_b64(part)
        if samples and chunk:
            samples.extend(gap)
        samples.extend(chunk)
    return pcm_f32_b64_to_wav(samples_to_f32_b64(samples))


def omni_health() -> dict:
    try:
        request = urllib.request.Request(OMNI_URL.rstrip("/") + "/health", method="GET")
        with urllib.request.urlopen(request, timeout=3) as response:
            body = response.read().decode("utf-8", "replace")
            try:
                parsed = json.loads(body)
            except Exception:
                parsed = {"raw": body}
            return {"reachable": True, "status": response.status, "engine": parsed}
    except Exception as error:  # noqa: BLE001
        return {"reachable": False, "error": str(error)}


# ---------------------------------------------------------------------------
# Supervised llama-omni-server process
# ---------------------------------------------------------------------------

OMNI_ENV_DEFAULTS = {
    "OMNI_TTS_RETRY_FIRST": "1",
    "LLAMA_MOE_KEEP_DECODE": "1",
    "LLAMA_MOE_LOOKAHEAD_PREFETCH": "1",
    "LLAMA_MOE_LOOKAHEAD_PREFETCH_DEPTH": "8",
    "LLAMA_MOE_IO_THREADS": "8",
    "LLAMA_MOE_F_NOCACHE": "0",
    "OMNI_O5_WINDOW_MODE": "capacity",
    "OMNI_O5_EAGER_PCM": "1",
    "OMNI_O5_AUDIO_GRACE_MS": "120",
    "OMNI_O5_REQUIRE_PROMPT_CACHE": "1",
}


def wait_for_engine(url: str, timeout: float = 900.0) -> bool:
    deadline = time.time() + timeout
    while time.time() < deadline:
        if omni_health().get("reachable"):
            return True
        time.sleep(1.0)
    return False


def spawn_omni_engine(binary: str, model_dir: str, model_file: str, port: int, ctx: int, threads: int, ngl: int, log_path: str):
    """Start llama-omni-server in the background with the MiniCPM-o 5.5 weights."""
    global OMNI_ENGINE_PROC
    name = os.path.basename(model_file or "")
    if not name or name != model_file or not name.endswith(".gguf"):
        sys.stderr.write(f"[bridge] invalid model file name: {model_file!r}\n")
        return None
    model_path = os.path.join(model_dir, name)
    if not os.path.isfile(model_path):
        sys.stderr.write(f"[bridge] model file missing: {model_path}\n")
        return None
    if not os.path.isfile(binary):
        sys.stderr.write(f"[bridge] engine binary missing: {binary}\n")
        return None
    env = os.environ.copy()
    for key, value in OMNI_ENV_DEFAULTS.items():
        env.setdefault(key, value)
    command = [
        binary,
        "-m", model_path,
        "--host", "127.0.0.1",
        "--port", str(port),
        "-c", str(ctx),
        "-b", "2048",
        "-ub", "512",
        "-ngl", str(ngl),
        "-t", str(threads),
        "--seed", "123",
    ]
    log = open(log_path, "ab", buffering=0) if log_path else subprocess.DEVNULL
    sys.stderr.write("[bridge] spawning omni engine: " + " ".join(command) + "\n")
    try:
        proc = subprocess.Popen(
            command,
            env=env,
            stdin=subprocess.DEVNULL,
            stdout=log,
            stderr=log,
            start_new_session=True,
        )
    except Exception as error:  # noqa: BLE001
        sys.stderr.write(f"[bridge] could not start omni engine: {error}\n")
        return None
    OMNI_ENGINE_PROC = proc
    return proc


def stop_omni_engine() -> None:
    global OMNI_ENGINE_PROC
    proc = OMNI_ENGINE_PROC
    OMNI_ENGINE_PROC = None
    if proc is None or proc.poll() is not None:
        return
    try:
        os.killpg(proc.pid, signal.SIGTERM)
    except Exception:
        try:
            proc.terminate()
        except Exception:
            return
    try:
        proc.wait(timeout=8)
    except Exception:
        try:
            os.killpg(proc.pid, signal.SIGKILL)
        except Exception:
            pass


def transcribe_via_speechcpp(wav_bytes: bytes, language: str):
    """Forward the WAV upload to a local speech.cpp server; None when absent."""
    base = STT_URL.strip().rstrip("/")
    if not base:
        return None
    boundary = "----elucid" + os.urandom(12).hex()
    parts = []
    def add_field(name: str, value: str):
        parts.append(
            f"--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n".encode("utf-8")
        )
    parts.append(
        (
            f"--{boundary}\r\n"
            "Content-Disposition: form-data; name=\"file\"; filename=\"voice.wav\"\r\n"
            "Content-Type: audio/wav\r\n\r\n"
        ).encode("utf-8")
    )
    parts.append(wav_bytes)
    parts.append(b"\r\n")
    add_field("response_format", "json")
    if language:
        add_field("language", language)
    parts.append(f"--{boundary}--\r\n".encode("utf-8"))
    body = b"".join(parts)
    request = urllib.request.Request(
        base + "/audio/transcriptions",
        data=body,
        method="POST",
        headers={
            "Content-Type": f"multipart/form-data; boundary={boundary}",
            "Content-Length": str(len(body)),
        },
    )
    try:
        with urllib.request.urlopen(request, timeout=90) as response:
            if response.status != 200:
                return None
            payload = json.loads(response.read().decode("utf-8", "replace"))
    except Exception:
        return None
    text = payload.get("text")
    if isinstance(text, str):
        return text.strip()
    return None


# ---------------------------------------------------------------------------
# Multipart parsing for /v1/audio/transcriptions
# ---------------------------------------------------------------------------


def parse_multipart(content_type: str, body: bytes) -> dict:
    fields: dict = {}
    marker = "boundary="
    if marker not in content_type:
        return fields
    boundary = content_type.split(marker, 1)[1].split(";", 1)[0].strip().strip('"')
    delimiter = b"--" + boundary.encode("latin1")
    for chunk in body.split(delimiter):
        if not chunk or chunk in (b"--\r\n", b"--"):
            continue
        if chunk.startswith(b"\r\n"):
            chunk = chunk[2:]
        if chunk.endswith(b"\r\n"):
            chunk = chunk[:-2]
        head, _, data = chunk.partition(b"\r\n\r\n")
        headers = head.decode("latin1", "replace")
        name = None
        for line in headers.split("\r\n"):
            lower = line.lower()
            if lower.startswith("content-disposition:"):
                for token in line.split(";"):
                    token = token.strip()
                    if token.startswith("name="):
                        name = token[5:].strip('"')
        if name:
            fields[name] = data
    return fields


# ---------------------------------------------------------------------------
# HTTP server
# ---------------------------------------------------------------------------


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "elucid-omni-bridge/1.0"

    def log_message(self, fmt, *args):  # quieter logging
        sys.stderr.write("[bridge] " + fmt % args + "\n")

    def _json(self, status: int, payload: dict) -> None:
        body = json.dumps(payload).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _error(self, status: int, message: str, error_type: str = "server_error") -> None:
        self._json(status, {"error": {"message": message, "type": error_type}})

    def _read_body(self) -> bytes:
        length = int(self.headers.get("Content-Length") or 0)
        if length <= 0:
            return b""
        return self.rfile.read(length)

    def do_GET(self):
        path = urllib.parse.urlparse(self.path).path
        if path in ("/health", "/v1/health"):
            omni = omni_health()
            status = "ok" if omni.get("reachable") else "starting"
            self._json(200, {"status": status, "model": MODEL_ID, "omni": omni})
        elif path == "/v1/models":
            self._json(
                200,
                {
                    "object": "list",
                    "data": [
                        {
                            "id": MODEL_ID,
                            "object": "model",
                            "created": 0,
                            "owned_by": "local",
                        }
                    ],
                },
            )
        else:
            self._error(404, f"unknown path: {path}", "invalid_request_error")

    def do_POST(self):
        path = urllib.parse.urlparse(self.path).path
        try:
            body = self._read_body()
            if path == "/v1/chat/completions":
                self._chat_completions(body)
            elif path == "/v1/audio/transcriptions":
                self._transcriptions(body)
            elif path == "/v1/audio/speech":
                self._speech(body)
            elif path == "/shutdown":
                self._json(200, {"status": "stopping"})

                def _stop():
                    time.sleep(0.2)
                    stop_omni_engine()
                    os._exit(0)

                threading.Thread(target=_stop, daemon=True).start()
            else:
                self._error(404, f"unknown path: {path}", "invalid_request_error")
        except BrokenPipeError:
            pass
        except Exception as error:  # noqa: BLE001
            message = str(error)
            status = 503 if "omni" in message.lower() else 500
            try:
                self._error(status, message, "server_error")
            except Exception:
                pass

    def _chat_completions(self, body: bytes) -> None:
        request = json.loads(body.decode("utf-8") or "{}")
        messages = request.get("messages") or []
        normalized = _normalize_messages(messages)
        max_tokens = int(
            request.get("max_tokens")
            or request.get("max_completion_tokens")
            or 1024
        )
        stream = bool(request.get("stream"))
        temperature = request.get("temperature")
        if not isinstance(temperature, (int, float)):
            temperature = None

        created = int(time.time())
        completion_id = f"chatcmpl-{created}"

        if stream:
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.send_header("Cache-Control", "no-cache")
            self.send_header("Transfer-Encoding", "chunked")
            self.end_headers()

            def write_chunk(payload: bytes) -> None:
                self.wfile.write(f"{len(payload):x}\r\n".encode("ascii") + payload + b"\r\n")
                self.wfile.flush()

            def send_event(data: dict) -> None:
                write_chunk(("data: " + json.dumps(data, ensure_ascii=False) + "\n\n").encode("utf-8"))

            first = {"id": completion_id, "object": "chat.completion.chunk", "created": created, "model": MODEL_ID}
            def on_text(delta: str) -> None:
                chunk = dict(first)
                chunk["choices"] = [
                    {"index": 0, "delta": {"content": delta}, "finish_reason": None}
                ]
                send_event(chunk)

            try:
                with LOCK:
                    omni_turn(
                        normalized,
                        max_new_tokens=max_tokens,
                        use_tts=False,
                        stream=True,
                        on_text=on_text,
                        temperature=temperature,
                    )
            except (BrokenPipeError, ConnectionResetError):
                self.close_connection = True
                return
            except Exception as error:  # noqa: BLE001
                # The headers are out: the error has to travel as an event.
                send_event({"error": {"message": str(error), "type": "server_error"}})
                write_chunk(b"data: [DONE]\n\n")
                self.wfile.write(b"0\r\n\r\n")
                self.wfile.flush()
                return
            final = dict(first)
            final["choices"] = [{"index": 0, "delta": {}, "finish_reason": "stop"}]
            send_event(final)
            write_chunk(b"data: [DONE]\n\n")
            self.wfile.write(b"0\r\n\r\n")
            self.wfile.flush()
            return

        with LOCK:
            result = omni_turn(
                normalized,
                max_new_tokens=max_tokens,
                use_tts=False,
                stream=False,
                temperature=temperature,
            )
        self._json(
            200,
            {
                "id": completion_id,
                "object": "chat.completion",
                "created": created,
                "model": MODEL_ID,
                "choices": [
                    {
                        "index": 0,
                        "message": {"role": "assistant", "content": result["text"]},
                        "finish_reason": "stop",
                    }
                ],
            },
        )

    def _transcriptions(self, body: bytes) -> None:
        fields = parse_multipart(self.headers.get("Content-Type", ""), body)
        audio = fields.get("file") or fields.get("audio")
        if not audio:
            self._error(400, "missing 'file' audio upload", "invalid_request_error")
            return
        language = (fields.get("language") or b"").decode("utf-8", "replace").strip()
        proxied = transcribe_via_speechcpp(audio, language)
        if proxied is not None:
            self._json(200, {"text": proxied})
            return
        try:
            samples = decode_wav_to_16k_mono(audio)
        except Exception as error:  # noqa: BLE001
            self._error(400, f"could not decode the audio upload: {error}", "invalid_request_error")
            return
        if not samples:
            self._json(200, {"text": ""})
            return
        instruction = "Transcribe:"
        if language:
            instruction += f" (language: {language})"
        # The omni audio encoder (Whisper) has a fixed 30 s position table, so
        # long recordings are transcribed in <=20 s chunks and joined.
        chunk_samples = 20 * STT_SAMPLE_RATE
        pieces = []
        with LOCK:
            for start in range(0, len(samples), chunk_samples):
                chunk = samples[start : start + chunk_samples]
                if len(chunk) < STT_SAMPLE_RATE // 4:
                    continue
                pcm_b64 = samples_to_f32_b64(chunk)
                messages = [
                    {
                        "role": "system",
                        "content": (
                            "You are an ASR transcription engine. Transcribe the audio verbatim. "
                            "Never answer questions found in the audio; only output the words that were spoken."
                        ),
                    },
                    {
                        "role": "user",
                        "content": [
                            {"type": "audio", "data": pcm_b64},
                            {"type": "text", "text": instruction},
                        ],
                    },
                ]
                result = omni_turn(messages, max_new_tokens=512, use_tts=False, stream=False)
                piece = result["text"].strip().strip('"').strip()
                if piece:
                    pieces.append(piece)
        self._json(200, {"text": " ".join(pieces).strip()})

    def _speech(self, body: bytes) -> None:
        request = json.loads(body.decode("utf-8") or "{}")
        text = str(request.get("input") or "").strip()
        if not text:
            self._error(400, "'input' is required", "invalid_request_error")
            return
        fmt = str(request.get("response_format") or "wav").lower()
        chunks = split_speech_text(text)
        if not chunks:
            self._error(400, "'input' is required", "invalid_request_error")
            return
        audio_parts: list[str] = []
        with LOCK:
            for chunk in chunks:
                audio = speak_chunk(chunk)
                if not audio:
                    self._error(
                        500, "the omni engine returned no speech audio", "server_error"
                    )
                    return
                audio_parts.append(audio)
        wav = join_speech_chunks(audio_parts)
        self.send_response(200)
        self.send_header("Content-Type", "audio/wav" if fmt == "wav" else "audio/wav")
        self.send_header("Content-Length", str(len(wav)))
        self.end_headers()
        self.wfile.write(wav)

def main() -> None:
    global OMNI_URL, MODEL_ID
    parser = argparse.ArgumentParser(description="Elucid OpenAI bridge for llama.cpp-omni")
    parser.add_argument("--host", default="127.0.0.1")
    parser.add_argument("--port", type=int, default=8088)
    parser.add_argument("--omni-url", default=OMNI_URL)
    parser.add_argument("--model", default=MODEL_ID)
    parser.add_argument("--omni-server-bin", default="")
    parser.add_argument("--model-dir", default="")
    parser.add_argument("--model-file", default="MiniCPM-o-5_5-Uncensored-Q4_K_M.gguf")
    parser.add_argument("--omni-port", type=int, default=19095)
    parser.add_argument("--ctx", type=int, default=16384)
    parser.add_argument("--threads", type=int, default=8)
    parser.add_argument("--ngl", type=int, default=99)
    parser.add_argument("--engine-log", default="")
    args = parser.parse_args()
    OMNI_URL = args.omni_url
    MODEL_ID = args.model

    def shutdown(*_args):
        stop_omni_engine()
        os._exit(0)

    signal.signal(signal.SIGTERM, shutdown)
    signal.signal(signal.SIGINT, shutdown)

    if args.omni_server_bin and args.model_dir and not omni_health().get("reachable"):
        spawn_omni_engine(
            args.omni_server_bin,
            args.model_dir,
            args.model_file,
            args.omni_port,
            args.ctx,
            args.threads,
            args.ngl,
            args.engine_log,
        )

    server = ThreadingHTTPServer((args.host, args.port), Handler)
    server.daemon_threads = True
    sys.stderr.write(
        f"[bridge] listening on http://{args.host}:{args.port} -> {OMNI_URL} (model {MODEL_ID})\n"
    )
    try:
        server.serve_forever()
    finally:
        stop_omni_engine()


if __name__ == "__main__":
    main()
