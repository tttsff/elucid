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
