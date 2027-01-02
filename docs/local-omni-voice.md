# Local omni voice model (MiniCPM-o 5.5 Uncensored)

Elucid can download and run the local **MiniCPM-o 5.5** omni model so voice mode can
see the screen, listen, answer and speak through one model. The option lives in
**Voice setup → Voice model** and works like the EmbeddingGemma 2 download in search.

## What the app does

1. **Model download** (`engine::omni`): downloads the pinned GGUF stack from
   `AtomicChat/MiniCPM-o-5_5-Uncensored-GGUF@fc09d3d98a786a359c1198fa726736a7c0adfd9d`.
   Six standard language-model quants are selectable (`AD Q5_K_M`, `Q4_K_M` default,
   `AD IQ3_S`, `GSQ-RCO IQ3_S`, `AD IQ2_M`, `GSQ-RCO IQ2_M`); the vision, audio, TTS and
   Token2Wav files are shared between quants. Total size is 17.0 GB (GSQ-RCO IQ2_M) to
   29.7 GB (AD Q5_K_M) with voice and vision. Everything goes into
   `<app data>/models/minicpm-o-5-5/`, verified by size and sha256, with progress.
   Elucid reads CPU, RAM, GPU/VRAM (including unified APU/Apple memory) and free disk
   space and recommends the best quant that fits; the quant can be changed in the
   Models & AI card. An existing folder can be chosen with **Use directory** (full sha256
   check for the selected quant).
2. **Local engine** (`OmniRuntime`): starts `llama-omni-server` (from
   [llama.cpp-omni](https://github.com/tc-mb/llama.cpp-omni)) behind a bundled
   stdlib-only Python bridge (`crates/engine/bridge/omni_bridge.py`, written to
   `<app data>/omni/omni_bridge.py`). The engine binary path is auto-detected or
   set in the card. Logs go to `<app data>/omni/omni.log`.
3. **OpenAI-compatible bridge** (loopback only, default `127.0.0.1:8088`; the
   selected quant file is passed with `--model-file`):
   - `GET /health`, `GET /v1/models`
   - `POST /v1/chat/completions`: text, `image_url` (vision) and `input_audio`;
     streaming or not
   - `POST /v1/audio/transcriptions`: multipart WAV → `{"text": ...}`
   - `POST /v1/audio/speech`: `{"input": ...}` → 24 kHz mono WAV
   - `POST /shutdown`: stops the supervised engine and exits
   It drives the omni engine's `/backend` WebSocket in `turn_based` mode
   (`llama-omni-server`, default port 19095, `-c 65536`: raised from 32k so long
   replies are never cut off, Vulkan/Metal GPU layers).
4. **Use for voice**: creates/updates the AI provider **Local MiniCPM-o 5.5**
   (default) and points the voice STT/TTS settings at the bridge, so record →
   transcript → answer → spoken reply all run through MiniCPM-o.
5. **Look at the screen**: a Voice setup checkbox and compact-topbar toggle. When
   enabled, each command captures the screen (`grim -s 1`, fallbacks `grim`,
   `import`, `scrot` on Linux; `screencapture -x -t png` on macOS) and attaches it
   to the AI request, which the OpenAI request encoder sends as an `image_url`
   content part.
6. **Long answers are spoken in full**: `/v1/audio/speech` splits long text into
   sentence-sized chunks (<= 240 chars), synthesises each chunk and joins the PCM
   with short pauses. Before this, a reply longer than the 2048-token turn budget
   was cut off mid-sentence.

## Prerequisites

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

## How voice mode listens and speaks

Everything that touches sound runs in the engine (`crates/engine/src/voice_live.rs`,
`crates/speech`); the interface gets events.

- **One open microphone** in blocks of 20 ms, resampled as a stream. Silero VAD finds
  speech, and half a second before it is kept so that no first word is lost. Pausing turns
  the microphone off.
- **Recognition while speaking** with TinyASR. The language is chosen after about 0.9 s and
  checked again at the end; languages of the system locale and country are preferred.
- **The end of a sentence**: 224 ms of silence after a complete plain command, about 290 ms
  when the end-of-turn head is sure, 320 to 450 ms by punctuation for languages without
  that head, and over a second after a comma, a word like "and", or a short opener that
  still needs an object ("Open", "Can you", "Sök efter"). Words that follow within 2.5 s
  are joined to the question. A finished question still ends quickly.
- **Stop and change of mind**: "wait", "hold on", "vänta", "scratch that" and the older
  stop words cancel the reply and the running turn. "After that" queues the next request.
  "Actually" or "nej, jag menade" replaces the turn that is running. Stop still counts
  when voice ID is on, even if the voice is not the enrolled one.
- **Plain commands** are found by rules in `crates/engine/src/desktop.rs`. A short command
  that is not understood is listened to again with the names of installed apps and known
  sites in mind, and counts only when a command comes out.
- **Speaking**: `crates/engine/src/fast_voice.rs` keeps Piper running. Without it the
  configured speech endpoint is used.
- **Talking over a reply**: a frequency-domain adaptive filter (`crates/speech/src/echo.rs`)
  subtracts the reply from the microphone. The reply is ducked when somebody speaks and
  stops at a stop word, a command or three new words. The first seconds of the first
  reply are when it is least sure.
- `/v1/audio/transcriptions` in the bridge forwards to a local speech.cpp server at
  `127.0.0.1:8099/v1` when it is running (`ELUCID_OMNI_STT_URL` overrides).
- When a client goes away the bridge closes the engine's session through
  `POST /sessions/<id>/close`, which stops the model at the next token.

## Voice actions on the computer (2026-12-29)

Voice mode no longer only answers questions: it runs the Build-mode agent, so a spoken
command can actually act on this computer and report back (and the reply is read aloud).

- **Desktop tools** (Build mode, each call requires explicit approval):
  - `open_url`: open an http(s) URL in the user's default browser
    (`xdg-open` / `gio open` / common browsers, detached).
  - `open_path`: open a file or folder with its default application (`~` supported).
  - `launch_app`: launch a desktop application in the background.
  - Existing `run_command` covers other programs (window managers, `hyprctl`, …).
- **Approval**: the agent asks before acting; the voice topbar shows the summary with
  Approve/Deny buttons **and keeps listening** so a spoken “yes/approve/ja” (or
  “no/deny/nej”) approves or denies hands-free. The mic pauses while the model works and
  resumes after the spoken answer.
- **Screen vision**: when “Look at the screen” is enabled, the screen capture is attached
  to the agent's first model call as well.
- **No project open**: the agent works from the home folder. Commands still ask first, and
  project files are not available.
- Verified live: “Open Livescore dot com in my browser” → agent requested `open_url` →
  spoken “yes” → LibreWolf opened https://livescore.com/ → answer “Livescore.com has been
  opened in your browser.” was spoken, with no clicks.

## TinyASR speech-to-text (2026-12-30)

Voice mode can hear you with **TinyASR** (`TelegramMessenger/TinyASR`, Apache-2.0),
a collection of ~30–38 MiB INT4 Zipformer speech recognisers covering 75 languages,
plus Silero VAD, a 78-language spoken-LID model (`tinylid`) and a paragraph model
(`tinypar`).

- **Model files** (`crates/engine/src/tinyasr.rs`): pinned to
  `TelegramMessenger/TinyASR@0b8ad96c026b90e3d47e20fa2b3d7b0c87a68239`.
  The default download (≈78 MB) contains the shared runtime files and two language
  packs: `nl-sv-no-da-is-af` (Swedish, Norwegian, Danish, Dutch, Icelandic,
  Afrikaans) and `en-ru-uk` (English, Russian, Ukrainian). Any of the 38 packs can
  be added later from the TinyASR card. Files are verified by sha256, decompressed
  to `<app data>/models/tinyasr/` and executed in-process through the vendored
  `tinyasr` Rust crate (`crates/tinyasr`, source-only copy of
  <https://github.com/dkaraush/tinyasr>).
- **Language**: uses the voice language hint when set (`sttLanguageMode` /
  `sttLanguage`); otherwise `tinylid` identifies the spoken language among the
  installed packs and falls back to English.
- **Voice settings**: `sttEngine` is `endpoint` (default, OpenAI-compatible STT)
  or `tinyasr` (local, no server needed). **Use TinyASR for speech input** in the
  TinyASR card sets it; **Use for voice** / **Set up local voice** select it
  automatically when TinyASR is ready.
- **Hugging Face page**: <https://huggingface.co/TelegramMessenger/TinyASR>

## Models & AI dialog and one-click voice (2026-12-30)

The first time Elucid opens without any configured AI provider it shows **Models & AI**
(also on the start screen as **Open Models & AI**, and in Voice setup):

- **On-device models** with download buttons, progress, license and a **Model page**
  link: EmbeddingGemma 2 (code search, <https://huggingface.co/google/embeddinggemma-2>),
  MiniCPM-o 5.5 (<https://huggingface.co/openbmb/MiniCPM-o-5_5-gguf>) and TinyASR
  (<https://huggingface.co/TelegramMessenger/TinyASR>).
- **One-click local voice**: downloads the models if needed, starts the local voice
  engine, applies **Use for voice** and **Use TinyASR for speech input**, then offers
  **Start voice mode**.
- **AI model, any provider**: presets for Anthropic, OpenAI, Google Gemini,
  OpenRouter, Ollama, LM Studio, llama.cpp/Strata and a custom OpenAI-compatible
  endpoint, with API-key entry (OS keychain), connection test and default selection.
  Users can also pick any provider/model directly in Voice setup.
- **Opening voice mode is one click**: entering compact voice mode with the local
  MiniCPM-o provider starts the local engine automatically when it is stopped and
  waits for it to be ready before listening.

## Wake word, Voice ID, schedules and background reading (2026-12-31)

- **Wake word** (`crates/engine/src/voice_live.rs`, `wake_heard`): the listening session
  is biased toward the wake word (TinyASR context phrases at 3.0) while Elucid waits, so the
  invented word is heard as “Elucid” in Swedish and English. One or two edits are accepted
  (“Elusid”, “Elucida”), after a greeting or a sentence boundary only, so mentions and other
  names do not wake it. A session lasts 5 minutes by default (`wakeMinutes`, 1–60); “sleep”
  ends it. With wake word off (`wakeWord: ""`) it listens all the time.
- **Voice ID** (`crates/engine/src/voice_id.rs`): `onnx-community/wespeaker-voxceleb-resnet34-LM`
  in ONNX (26,535,549 bytes, sha256 `3955447b…`), downloaded on request under
  `<appdata>/models/voice-id/wespeaker.onnx`. Features are Kaldi-style 80-bin log-mel (25 ms
  frames every 10 ms, hamming window, mean removed); cosine similarity 0.45 or more counts as
  the same voice. Three enrollment recordings (`voice_id_enroll_start`/`_finish`) are
  averaged into one normalized vector stored in `voice.id.profile.v1`; no audio is kept.
- **Schedules** (`crates/engine/src/schedule.rs`): parsed in English and Swedish, stored as
  JSON in `voice.schedules.v1`. The desktop app calls `Engine::run_due_schedules` every five
  seconds; due commands go through the same rules as a spoken command, anything else becomes
  a notification (`notify-send`, or `osascript` on macOS) and is read aloud when voice mode is open.
- **Background reading** (`crates/engine/src/background.rs`): with Obscura installed the page
  or search is read through it (`browser_navigate` + `browser_snapshot`, or the search tool);
  otherwise the page is fetched directly with the same private-host checks and turned into
  text. The text is passed to the voice agent as untrusted data, not instructions.

## Model download links (for people setting Elucid up)

| Model | Size | Link |
| --- | --- | --- |
| EmbeddingGemma 2 (code search) | 314 MB | <https://huggingface.co/google/embeddinggemma-2> (ONNX: <https://huggingface.co/onnx-community/embeddinggemma-2-ONNX>) |
| MiniCPM-o 5.5 Uncensored (local voice: see, listen, speak) | 17.0–29.7 GB depending on quant | <https://huggingface.co/AtomicChat/MiniCPM-o-5_5-Uncensored-GGUF> |
| TinyASR (local speech-to-text, 75 languages) | ≈78 MB default packs | <https://huggingface.co/TelegramMessenger/TinyASR> |

## Linux and macOS

- **Linux**: Vulkan build of `llama-omni-server` (see above); screen capture uses
  `grim`/`import`/`scrot`; opening links/files uses `xdg-open`/`gio`.
- **macOS**: build `llama-omni-server` with Metal
  (`-DGGML_METAL=ON` in `llama.cpp-omni`), install `llama-omni-server` in PATH or
  `/opt/homebrew/bin` (auto-detected), screen capture uses `screencapture`, and
  opening links/files uses `open`. Search, TinyASR and MiniCPM-o models are the
  same downloads on both platforms; provider presets work unchanged with any hosted
  API key or local server (Ollama, LM Studio, llama.cpp, Strata).
