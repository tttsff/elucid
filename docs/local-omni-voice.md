# Local omni voice model (MiniCPM-o 5.5)

Elucid can download and run the local **MiniCPM-o 5.5** omni model so voice mode can
see the screen, listen, answer and speak through one model. The option lives in
**Voice setup → Voice model** and works like the EmbeddingGemma 2 download in search.

## What the app does

1. **Model download** (`engine::omni`): downloads the pinned GGUF stack from
   `openbmb/MiniCPM-o-5_5-gguf@409762fc4236f3ed9b1e32bbcd68522a6ca4817f`
   (Q4_K_M LLM + vision + audio + TTS + Token2Wav, 24.7 GB) into
   `<app data>/models/minicpm-o-5-5/`, verified by size and sha256, with progress.
   An existing folder can be chosen with **Use directory** (full sha256 check).
2. **Local engine** (`OmniRuntime`): starts `llama-omni-server` (from
   [llama.cpp-omni](https://github.com/tc-mb/llama.cpp-omni)) behind a bundled
   stdlib-only Python bridge (`crates/engine/bridge/omni_bridge.py`, written to
   `<app data>/omni/omni_bridge.py`). The engine binary path is auto-detected or
   set in the card. Logs go to `<app data>/omni/omni.log`.
3. **OpenAI-compatible bridge** (loopback only, default `127.0.0.1:8088`):
   - `GET /health`, `GET /v1/models`
   - `POST /v1/chat/completions` — text, `image_url` (vision) and `input_audio`;
     streaming or not
   - `POST /v1/audio/transcriptions` — multipart WAV → `{"text": ...}`
   - `POST /v1/audio/speech` — `{"input": ...}` → 24 kHz mono WAV
   - `POST /shutdown` — stops the supervised engine and exits
   It drives the omni engine's `/backend` WebSocket in `turn_based` mode
   (`llama-omni-server`, default port 19095, `-c 16384`, Vulkan GPU layers).
4. **Use for voice**: creates/updates the AI provider **Local MiniCPM-o 5.5**
   (default) and points the voice STT/TTS settings at the bridge, so record →
   transcript → answer → spoken reply all run through MiniCPM-o.
5. **Look at the screen**: a Voice setup checkbox and compact-topbar toggle. When
   enabled, each command captures the screen (`grim -s 1`, fallbacks `grim`,
   `import`, `scrot`) and attaches it to the AI request, which the OpenAI request
   encoder sends as an `image_url` content part.

## Engine prerequisites

Build `llama-omni-server` from llama.cpp-omni with Vulkan (gfx1151 tested):

```bash
cmake -B build-vk -G Ninja -DCMAKE_BUILD_TYPE=Release -DGGML_VULKAN=ON \
  -DLLAMA_BUILD_TESTS=OFF -DLLAMA_BUILD_EXAMPLES=OFF
cmake --build build-vk --target llama-omni-server llama-omni-cli -j 24
```

Three local patches are required (they are committed on the local fork):

- `src/llama-quant.cpp`: rename the C++20 keyword-as-identifier `requires`.
- `tools/omni/audition.cpp`: fall back to the IGPU backend type (integrated Vulkan
  GPUs like Strix Halo report IGPU, not GPU).
- `tools/omni/omni.cpp`: evaluate `user_text` after vision/audio embeddings, and
  use each slice chunk's own token count (overview 70 vs slices 64 tokens)
  instead of reading past the slice buffer.

## Verified end to end

- Text chat `17 * 23` → `391`; streaming SSE works.
- Vision: PNG "ELUCID SEES 42" → `ELUCID SEES 42`; real 1440×900 screen capture
  described correctly.
- TTS 24 kHz WAV; STT round-trip ~0.8 s; app voice mode answered `391` and spoke it.
- UI tests 866 passed, lint 0 errors, `cargo test --workspace` exit 0 (1337 tests).

## Hands-free continuous voice mode (2026-12-29)

Voice mode (the compact floating topbar) is now hands-free and always listening:

- Entering voice mode starts continuous listening automatically (the mic button pauses/resumes it).
- `voice_recording_level` (engine) exposes the capture's live RMS/peak/elapsed time; the UI polls
  every 100 ms and runs a VAD: speech starts after two voiced polls (~200 ms), an utterance ends
  after 1.3 s of silence, and utterances shorter than 350 ms are ignored.
- On utterance end the engine stops the capture, trims leading/trailing silence
  (`prepare_for_stt`), transcribes and sends the transcript to the assistant — no wake word and
  no button press per turn. While the assistant thinks or speaks the mic pauses, then listening
  resumes automatically.
- Replies are actually played: `playVoiceAudio` decodes the TTS WAV and plays it; `Stop` or
  `stopActiveSpeech` cancels the answer and the playback, and the loop resumes listening.
- `/v1/audio/transcriptions` in the bridge forwards to a local speech.cpp (Qwen3-ASR) server at
  `127.0.0.1:8099/v1` when it is running (`ELUCID_OMNI_STT_URL` overrides; the omni audio model
  is the fallback). Long audio is split into <=20 s chunks for the Whisper encoder (30 s table),
  and the engine/server clamp/trim long audio so it can no longer crash the omni server.
- `/v1/audio/speech` retries up to 3x and appends a period for bare tokens like `10` (the talker
  otherwise samples EOS immediately). MiniCPM-o speaks English/Chinese best; no local engine has
  Swedish synthesis yet.

## Voice actions on the computer (2026-12-29)

Voice mode no longer only answers questions: it runs the Build-mode agent, so a spoken
command can actually act on this computer and report back (and the reply is read aloud).

- **Desktop tools** (Build mode, each call requires explicit approval):
  - `open_url` — open an http(s) URL in the user's default browser
    (`xdg-open` / `gio open` / common browsers, detached).
  - `open_path` — open a file or folder with its default application (`~` supported).
  - `launch_app` — launch a desktop application in the background.
  - Existing `run_command` covers other programs (window managers, `hyprctl`, …).
- **Approval**: the agent asks before acting; the voice topbar shows the summary with
  Approve/Deny buttons **and keeps listening** so a spoken “yes/approve/ja” (or
  “no/deny/nej”) approves or denies hands-free. The mic pauses while the model works and
  resumes after the spoken answer.
- **Screen vision**: when “Look at the screen” is enabled, the screen capture is attached
  to the agent's first model call as well.
- **No project open**: the agent needs an open project; without one voice mode falls back
  to the read-only explanation path and tells the user to open a project.
- Verified live: “Open Livescore dot com in my browser” → agent requested `open_url` →
  spoken “yes” → LibreWolf opened https://livescore.com/ → answer “Livescore.com has been
  opened in your browser.” was spoken, with no clicks.
