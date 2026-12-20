# Voice for Engine agents: capture, STT/TTS, UX and MVP

> Status: research basis for the voice increment. The user chose both native
> dictation and read-aloud, with dictation first; the memo's recommendation to
> defer TTS is superseded for the final target, but its phased ordering still
> applies. No voice implementation or microphone test was part of the research
> pass.

**Implementation update (2026-12-20):** the increment is implemented on branch
`build/engine-0.1`. See the [agent voice implementation and live check](2026-12-20-agent-voice.md)
for the shipped settings, native capture/endpoint clients, UI, tests, the
virtual-microphone check and its limits. The smallest useful shape differs from
this memo's proposed speech-profile table: this increment stores one STT and one
TTS endpoint in `voice.settings.v1`, and reads optional remote API keys from
`ENGINE_SPEECH_API_KEY` / `ENGINE_TTS_API_KEY` rather than an OS keychain.

**Packaging update (2026-12-20):** the final packaged build does not compile
cpal's native PipeWire backend. Its `libspa-sys` bindgen stage could not parse
Ubuntu 24.04's PipeWire 1.0.5 headers in the package rootfs (multiple libclang
versions were tried). The shipped voice backend set is PulseAudio plus ALSA;
PipeWire desktops use their PulseAudio compatibility server. The recommendation
below remains the research record, including the host development result. The
[final branch build notes](../release/2026-12-20-engine-0.1-final-build.md)
record the package and clean-install checks.

**Research date:** 2026-12-20. **Scope:** read-only research in Engine worktree
`engine-0.1` at `c4249e0` ("docs: record final package build and clean-install
evidence"). No Engine code was changed, no branch was switched, no model or
package was installed, and no microphone was recorded. Everything below is a
proposal and a set of research findings, not an implementation.

**Environment facts used throughout.** Engine's 0.1 Linux artifacts were built in
Ubuntu 24.04.5 with Tauri 2.13.1, WebKitGTK 2.52.6 and GStreamer from Ubuntu
24.04 (see `docs/release/clean-install-audit.md` and
`docs/release/2026-12-20-editor-agent-build.md`). The research host is different:
Hyprland on Wayland, WebKitGTK 2.54.5, GStreamer 1.28.10, PipeWire 1.6.12 with
the PulseAudio compatibility socket, and no `spd-say` (Speech Dispatcher). Its
XDG Desktop Portal exposes `org.freedesktop.portal.GlobalShortcuts` (version 4)
through a Hyprland backend. That host therefore overstates browser MediaRecorder
and Speech Dispatcher availability compared with the release baseline. The
findings below were not validated on the packaged Ubuntu 24.04 binary.

---

## Bottom line

1. **Capture audio natively in Rust (cpal), not in WebKitGTK.** WebKitGTK has no
   Web Speech recognition, and MediaRecorder/capture depends on GStreamer
   plugins and codecs that are not tied down by Engine's package baseline.
   Native capture also keeps audio out of JS, avoids a new web-content
   microphone grant, and works the same under X11 and Wayland. The cost is
   build/runtime dependencies on ALSA (and preferably native PipeWire/PulseAudio
   backends) plus real device testing.
2. **Transcribe with batch upload to a configurable OpenAI-compatible endpoint.**
   The endpoint may be remote or a loopback local engine. Do not hard-code a
   model name, do not bundle a model by default, and do not auto-fallback from a
   failed local engine to a remote one.
3. **Start with `speech_profiles` (STT endpoint/model/key) separate from
   `ai_providers`, plus a small `voice.settings` JSON object in `app_settings`.**
   Keys use a separate OS-keychain service. Raw audio is never persisted.
4. **The first cut is push-to-talk dictation into the Agent composer, not an
   always-listening assistant.** A microphone button plus an in-app shortcut,
   an editable transcription preview, and explicit Send is the right product
   boundary.
5. **Do not ship a global shortcut or TTS in that first cut.** The official
   Tauri global-shortcut plugin's Linux backend is X11-only; the Wayland
   GlobalShortcuts portal is more work and varies by compositor, and without a
   tray/overlay a global recording could be invisible. Start TTS later as an
   opt-in external endpoint or system TTS, not with a bundled Piper model.

A complete MVP with the recommended native capture, profile model, STT client,
consent/privacy UI, tests and packaging is roughly **15–20 engineer-days
(3–4 weeks for one engineer)**. A narrower ALSA-only capture pass is closer to
10–15 days. Global push-to-talk, a managed local engine, and TTS are separate
increments (estimates at the end).

---

## 1. Browser / WebKitGTK feasibility

### What is possible

`getUserMedia` is technically available in WebKitGTK. Since Tauri 2.13/wry
0.58 the host can answer WebKitGTK's permission-request signal with
`on_permission_request` (WebviewWindowBuilder), and wry's `PermissionKind`
includes `Microphone`. Tauri's documentation says Linux is fully supported for
this handler. **Engine does not currently register such a handler**; when
unhandled, wry's Linux default is deny. Therefore a browser-capture feature
would need a code change before it even reached the codec problems below.

That is the least of the browser issues.

### Web Speech API is not a viable path

- WebKitGTK does not implement the Web Speech API's `SpeechRecognition`; this is
  not a missing Tauri permission. The Tauri maintainers say recognition is not
  supported, and speech synthesis requires a specially built WebKitGTK
  ([Tauri discussion #8784](https://github.com/orgs/tauri-apps/discussions/8784)).
  MDN still marks `SpeechRecognition` as limited availability, and the
  implementations that do exist are browser-vendor services rather than a
  local, vendor-neutral API ([MDN SpeechRecognition](https://developer.mozilla.org/en-US/docs/Web/API/SpeechRecognition)).
- On Chrome the audio goes to Google and on Safari to Apple. That would break
  Engine's local-first promise, add a vendor the user did not choose, and fail
  offline. It cannot be the basis for "local" voice.

### MediaRecorder: the concrete WebKitGTK failure mode

WebKitGTK 2.50 moved media transcoding to GStreamer's `uritranscodebin`
([WebKitGTK 2.50 highlights](https://webkitgtk.org/2025/11/26/webkitgtk-2.50.html)).
WebKit's media-recorder work notes that WebM output requires GStreamer 1.24.9 or
newer. Ubuntu 24.04 ships GStreamer 1.24.2
([Ubuntu package](https://packages.ubuntu.com/noble/gstreamer1.0-plugins-bad)).
On WebKitGTK 2.52, `MediaRecorder` additionally needs the `uritranscodebin`
element from `gstreamer1.0-plugins-bad`, and a field report on Ubuntu 24.04
records **zero audio bytes** despite a live microphone track
([agaric issue #5730](https://github.com/jfolcini/agaric/issues/5730)). A second
report on Ubuntu 24.04/WebKitGTK 2.52.3 describes the same empty recording path
([unsloth issue #9543](https://github.com/unslothai/unsloth/issues/9543)). Those
are third-party field reports, not a reproduction here, but they point directly
at Engine's own clean-install baseline. Engine's declared runtime dependencies
do not include GStreamer's "bad" plugins, and the host's newer GStreamer would
hide the problem during development.

A browser implementation could avoid `MediaRecorder` by taking PCM from
`getUserMedia` through Web Audio/AudioWorklet and sending it to Rust. That
removes the encoder dependency but not the WebKit capture permission, the
webview→IPC audio transfer, or the need for Rust-side resampling. It is more
work for a path that still depends on the browser capture stack.

### The permission boundary is a poor fit for Engine

Tauri's `on_permission_request` callback receives only the webview and the
permission kind, **not the requesting origin**
([Tauri API](https://docs.rs/tauri/latest/tauri/webview/struct.WebviewWindowBuilder.html#method.on_permission_request)).
WebKitGTK's `UserMediaPermissionRequest` also exposes no requesting origin to
that handler. Granting microphone to the main webview is therefore a grant to
web content, not to a particular Engine UI. Engine embeds a sandboxed preview
iframe for the app under test; today that iframe lacks `allow="microphone"`
(`ui/src/components/PreviewPane.tsx`) and Permissions Policy blocks it, but that
single attribute is a fragile place to keep the boundary. The safer rule is
that no web content gets microphone access at all.

Note also that WebKitGTK/Tauri permission decisions can be remembered per
webview, while Engine's remote-consent model is deliberately per use.

### Verdict

Browser capture is feasible in principle, but it is not the more reliable path
for this app. It cannot provide local STT by itself, has known codec/package
failures on Engine's target baseline, needs an origin-blind microphone grant,
and would require the audio to cross into Rust anyway for either a local engine
or Engine's key/consent handling. **Use native Rust capture.**

---

## 2. Native capture

### Recommended stack

| Concern | Choice | Why |
| --- | --- | --- |
| Input | **cpal 0.18.2** (Apache-2.0) | Direct input callbacks, device/config enumeration, output too. |
| Resampling | **rubato** (MIT) | Convert the device's native 44.1/48 kHz (and channel count) to 16 kHz mono with anti-aliasing. |
| Encoding | **hound** (Apache-2.0), WAV PCM16 | Universal for the OpenAI-compatible API and for local engines; no codec dependencies. |
| Optional encode later | Opus via libopus/Ogg (BSD) | Smaller uploads; not worth the extra native dependency and decode path in the first cut. |
| Playback later | **rodio** (MIT/Apache-2.0) or cpal output | Only needed if spoken answers are added later. Not needed for capture. |

Do not use rodio for microphone capture; its input side is cpal, and the
higher-level API is not an advantage for this stateful, bounded recording.

### Linux backends and the ALSA trap

cpal's Linux default backend is ALSA. ALSA is required at build time even when a
native backend is enabled: `libasound2-dev` on Debian/Ubuntu, `alsa-lib-devel`
on Fedora. cpal 0.18.2 also has optional **native PipeWire** and **PulseAudio**
backends. Its README explicitly warns that when PipeWire/PulseAudio is running
it holds the ALSA `default` device, so a second ALSA stream can fail with a
device-busy error; it recommends using the native backends or the bridge devices
(`pipewire`, `pulse`) rather than `default`
([cpal README](https://github.com/RustAudio/cpal)).

**Recommendation:** enable cpal's `pipewire` and `pulseaudio` features, and at
runtime try native PipeWire, then PulseAudio, then ALSA, with clear per-backend
errors. This is more robust on the target desktops than an ALSA-only build. It
means extra build and runtime libraries: `libpipewire-0.3-dev`/`libpulse-dev`
at build time and the runtime library packages (on Ubuntu 24.04:
`libasound2t64`, `libpipewire-0.3-0t64`, `libpulse0`; package names differ on
older Debian/Ubuntu and RPM/Arch releases). The
AppImage should rely on host audio libraries; bundling a sound-server client is
unlikely to be worth the compatibility risk. If dependency minimization wins
over reliability for a first prototype, an ALSA-only build can be tested, but
it should not silently ship with the ALSA-default failure mode.

`jack` support is unnecessary for a normal desktop matrix.

### Capture pipeline

The stable Rust pipeline should be:

1. Choose the default input device (device selection can come later). Read its
   default supported input configuration; do not assume 16 kHz.
2. Open a cpal input stream for the device's native rate/channel count/sample
   format. Convert any supported sample format to `f32` and downmix to mono.
3. In the real-time callback, **only** push bounded frames into a channel. Do
   resampling, trimming, encoding and inference off the audio thread. Never
   block or run STT in the callback.
4. Enforce a hard clip limit (60 s is a sensible first cut; 120 s is still small
   in memory), and a minimum duration/silence gate. On the limit, stop the stream
   and finalize.
5. Downsample to 16 kHz mono, write a 16-bit PCM WAV to an in-memory buffer (no
   temp file), and hand that buffer to the STT client. 60 s at 16 kHz mono
   PCM16 is about 1.92 MB, far below the 25 MB upload limit used by OpenAI's
   transcription API ([OpenAI file transcription](https://developers.openai.com/api/docs/guides/speech-to-text)).
6. Drop the buffer after success, cancellation or failure. Do not write audio to
   the data directory, logs, diagnostics or crash paths. No background capture
   at startup.

Whisper-family models expect 16 kHz mono; 16 kHz WAV is also broadly accepted by
servers, so this format is the best common denominator. Opus/Ogg would reduce
upload size but adds a native encoder and requires local engines to decode it;
it is a later optimization. If long dictation becomes necessary, do not send
fixed 5 s chunks—silence-aware segmentation with a few hundred milliseconds of
overlap and the previous transcript as context is less lossy. A batch clip is
enough for push-to-talk.

### Permissions on X11, Wayland, PipeWire and PulseAudio

There is no general per-app microphone permission in the Linux desktop stack
that a native app can call. X11 and Wayland do not mediate audio. What controls
access is the user's PipeWire/PulseAudio session, file-system/socket
permissions, and any sandbox (Flatpak, AppArmor, etc.). A native app running in
the user's session can normally open the input device with no OS prompt.
Flatpak is the important exception: its `--socket=pulseaudio` permission includes
sound **input** as well as output, and it provides no per-recording prompt
([Flatpak sandbox permissions](https://docs.flatpak.org/en/latest/sandbox-permissions.html)).
Engine does not currently ship Flatpak; this matters if it is added later.

Consequences:

- **Do not describe this as "macOS-style microphone permission."** Engine must
  provide its own explicit consent and an unmistakable in-app recording state.
- A recording can be started while Engine is unfocused only if a global trigger
  exists. Without one (the MVP), there is no risk of an invisible global
  recording.
- If Flatpak is added, Engine's permission prompt is still the only per-use
  control; the sandbox grant is coarse.
- Audio device access can still fail for device-busy, no-default-device,
  unsupported-format, sandbox or hot-unplug reasons. These need their own error
  messages; a generic "permission denied" would be misleading.

### Packaging implications

- Add `libasound2-dev` to the Linux build dependencies; engine-dev CI images
  currently do not install it for Engine itself. Add cpal's native-feature build
  dependencies if those features are enabled.
- Add the runtime libraries to the `.deb` and `.rpm` `depends`, and to the Arch
  package metadata, in `apps/desktop/src-tauri/tauri.conf.json` and the generated
  packaging. The current lists only declare `ca-certificates`, `xdg-utils`, and
  the automatic GTK/WebKitGTK dependencies.
- Keep licenses/SBOM current. cpal is Apache-2.0 and the helper crates are
  permissive; `cargo-deny` must still check the new graph. System `libasound`
  is dynamically linked and should be represented in packaging/notices policy.
- AppImage: test on a clean host with PipeWire and with PulseAudio; do not assume
  the build host's audio packages are present. Bundle no model.

---

## 3. Speech-to-text options

### Comparison

Sizes below are upstream model files, not peak memory. "No model bundled" applies
to every option unless Engine's user explicitly downloads one.

| Option | Licence (code / weights) | Model footprint / languages | Runtime and streaming | Role |
| --- | --- | --- | --- | --- |
| **OpenAI-compatible endpoint, local or remote** | Engine client only; endpoint/data terms belong to the provider | Configured by user; server-owned | HTTP batch; some servers add SSE or Realtime; implementations vary | **MVP default.** One profile type covers remote services and loopback engines. |
| **whisper.cpp** | MIT / OpenAI Whisper weights MIT | Tiny 75 MiB, base 142 MiB, small 466 MiB, large-v3-turbo 1.5 GiB; large-v3-turbo-q5_0 547 MiB. Multilingual, many languages | CPU; optional CUDA, Vulkan, ROCm, Metal, OpenVINO; batch with VAD. Its `stream` example is repeated half-second batches, not true streaming. OAI-like server, default `/inference` | Best small offline engine. Use as an external local server first. |
| **whisper-rs** | Unlicense (public domain); maintained on Codeberg, crate 0.16.0 | Same whisper.cpp models | In-process binding; C++ build; optional GPU features | Optional later wrapper if in-process is needed; not a default dependency. |
| **speech.cpp with Qwen3-ASR** | MIT runtime / Qwen3-ASR weights Apache-2.0 | Qwen3-ASR-0.6B: Q4_K 0.51 GB, Q8_0 0.84 GB; 1.7B: Q4 1.16 GB, Q8 2.18 GB. 30 languages plus 22 Chinese dialects in this port | CPU, Vulkan, Metal via ggml; OpenAI audio API and Realtime server; Qwen3-ASR port supports long audio and live mode through VAD/draft, but **not** qwen-asr's native streaming and no timestamps | **Best clean-licence local candidate.** Newer, fast-moving project; pin a release. External `speech serve` now; managed sidecar later. |
| **sherpa-onnx** | Apache-2.0 code; model licences vary | Many streaming/batch ASR models, plus TTS/VAD/diarization. Sizes vary by chosen model | ONNX Runtime; official Rust API and Tauri examples; true streaming available | Strong in-process choice **only if** offline streaming and/or TTS become product requirements. Adds native libs and model management. |
| **faster-whisper / speaches** | MIT / Whisper weights MIT | Same Whisper families; CTranslate2 quantized models | Python 3.9+; CPU int8 or NVIDIA GPU. Speaches offers an OpenAI-compatible server with streaming and Realtime | External local service for Python/Docker users; not embedded in the Rust app. |
| **Vosk** | Apache-2.0 code; per-model licences vary (Apache, LGPL, AGPL, CC-BY-NC etc.) | Small models around 40–50 MB, ~300 MB runtime RAM; 20+ languages | CPU streaming API; native library | Low-footprint streaming fallback; lower accuracy/punctuation and more model-licence checking. |
| **Parakeet (NVIDIA)** | Code (NeMo) Apache-2.0; weights **CC-BY-4.0** | 0.6B; 25 European languages in v3; 1.26 GB F16 in speech.cpp; 16 kHz mono input | NeMo prefers NVIDIA GPU; speech.cpp (CPU/Vulkan) and ONNX conversions offer local CPU paths; not streaming in the model's primary API | Optional high-accuracy English/European option; attribution required. Not a default. |

Sources: [whisper.cpp](https://github.com/ggml-org/whisper.cpp),
[whisper.cpp models](https://github.com/ggml-org/whisper.cpp/blob/master/models/README.md),
[whisper.cpp server](https://github.com/ggml-org/whisper.cpp/blob/master/examples/server/README.md),
[whisper-rs](https://codeberg.org/tazz4843/whisper-rs),
[speech.cpp](https://github.com/nyosegawa/speech.cpp) and its
[model/licence catalogue](https://github.com/nyosegawa/speech.cpp/blob/main/docs/models.md),
[sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx),
[faster-whisper](https://github.com/SYSTRAN/faster-whisper),
[speaches](https://github.com/speaches-ai/speaches),
[Vosk](https://github.com/alphacep/vosk-api) and
[Vosk models](https://alphacephei.com/vosk/models), and
[Parakeet v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3).

### What the API shape means for a vendor-neutral client

- **The OpenAI-compatible audio API is useful but not one fixed shape.** The
  common batch route is multipart `POST {base}/audio/transcriptions` with
  `file`, `model`, and optionally language. Current OpenAI docs recommend
  `gpt-transcribe` and say its language hint is an array field, `languages`,
  replacing the singular `language` used by older/local models. They also mark
  `whisper-1`, `gpt-4o-transcribe`, `gpt-4o-mini-transcribe` and related
  transcription models for shutdown on 2027-02-26
  ([OpenAI file transcription](https://developers.openai.com/api/docs/guides/speech-to-text)).
  A generic local server is likely to implement the older singular form.
- Do not hard-code a model or send both language forms. Model the dialect as a
  profile/capability setting (for example `none`, `language`, or `languages`),
  default to no hint, show it in the UI, and make it testable. If Engine sends a
  language hint, it must know which field the selected endpoint accepts.
- whisper.cpp's server defaults to `/inference`, not
  `/v1/audio/transcriptions`; an operator can set `--inference-path` to make the
  path match. speech.cpp and speaches expose the OpenAI audio routes directly.
  This should be documented for local-engine setup, not hidden behind a
  misleading "OpenAI-compatible" label.
- Remote and local providers are distinguished by endpoint address, not by the
  name the user gives the profile. `engine-ai` already has a loopback helper
  (`is_loopback_url`). Reuse that definition; do not treat a LAN IP as local.
- Network privacy: use HTTPS for remote endpoints where available, do not
  follow redirects that send a bearer key to a different origin, and for
  loopback profiles explicitly bypass ambient HTTP proxies so a "local" clip
  cannot be routed through a proxy. Keep API keys out of the database, errors
  and logs.
- Startup must make no STT request. A profile save and a user-triggered "test"
  are separate actions; a test should state that it may upload a sample.

### Batch first; streaming only when a provider really supports it

The MVP should record a complete push-to-talk clip and request a final
transcript. "Live" in the first cut means a visible recording timer and input
level, not live words. This is honest and portable.

Real-time ASR is a different contract per backend: OpenAI uses a Realtime
session, speech.cpp offers `/v1/realtime`, speaches has a Realtime API, and
sherpa-onnx/Vosk have true streaming decoders. whisper.cpp's live example and
speech.cpp's live mode are repeated inference with VAD/drafting, not one
continuous decoder. A later streaming feature needs a separate capability and
provider interface; do not fake it by uploading fixed 5 s slices.

### Local-engine strategy

**MVP:** support a user-configured loopback endpoint. The product does not
install, download or manage a model. Suggested setup documentation can show
whisper.cpp (small/base models), speech.cpp (`speech serve` with
Qwen3-ASR-0.6B or Parakeet) and speaches. The settings page can explain that
local means "audio stays on this device" and that the local server/model is the
user's choice and licence responsibility. A connection test is explicit and
optional.

**Optional managed local engine, later:** if one-click local setup is required,
speech.cpp is the strongest current fit: MIT runtime, no Python/CUDA, Linux CPU
and Vulkan builds, a local OpenAI audio server, and Apache-2.0 Qwen3-ASR weights.
Offer it as an explicit, optional download of a **pinned** release and a chosen
model (for example Qwen3-ASR-0.6B Q4_K, 0.51 GB), show size/licence/SHA-256 and
require a separate download consent. Never download it on startup or silently
update it. `speech.cpp` already checks model SHA-256 against its catalogue. A
second path is an in-process sherpa-onnx engine if true streaming and TTS become
requirements; whisper-rs remains the small-model in-process option. None of
these should be in Engine's default bundles in the first release.

An in-app sidecar also adds process supervision, update and attack-surface
questions. Engine already supervises user/project processes, but this would be
Engine-controlled code; treat it as a separate security review.

---

## 4. Text-to-speech (TTS)

**Recommendation: defer TTS, and when it is added, make it opt-in and
endpoint-based.** The first voice increment should not speak agent replies.
Speaking answers is a new outbound data path, needs a clear stop/interrupt
model, and would compete with the microphone for audio while either is active.

If spoken answers become a requirement, these are the relevant options:

- **Separately configured OpenAI-compatible `/audio/speech` endpoint**:
  consistent with the STT design, local or remote, and no model in Engine.
  OpenAI's speech API itself is moving: all of its `/audio/speech` models are
  marked for shutdown on 2027-01-06, and new OpenAI integrations are directed to
  the Realtime API rather than `/audio/speech`
  ([OpenAI text to speech](https://developers.openai.com/api/docs/guides/text-to-speech)).
  Local/generic OpenAI-compatible servers commonly still use `/audio/speech`.
  The endpoint dialect, model and voice must therefore be configuration, not a
  hard-coded default. Remote use requires the same per-use consent as remote
  STT.
- **speech.cpp / Qwen3-TTS:** speech.cpp's catalogue includes Qwen3-TTS-0.6B and
  1.7B, Apache-2.0 weights with MIT runtime, 0.6B files at 0.76 GB (Q4_K) to
  1.21 GB (Q8_0), ten languages and nine named voices, with CPU/Vulkan/Metal
  backends. If the user is already running speech.cpp for STT, this is the
  convenient optional local TTS. It is still a model download, not a default.
- **Kokoro-82M:** Apache-2.0 weights, 82M parameters, 24 kHz, eight languages and
  54 voices in v1.0. Quality is good and the model is small, but the official
  stack is Python/PyTorch with `misaki`/`espeak-ng` pronunciation dependencies;
  running it in Rust would mean ONNX Runtime or a bundled Python environment.
  It is an attractive later option, not a zero-footprint MVP default.
- **Piper:** do **not** bundle it as-is. Current Piper (`piper1-gpl`) is
  GPL-3.0-or-later and embeds GPL espeak-ng. Voice licensing is separate and
  uneven: voice MODEL_CARDs often describe only their direct dataset, many
  voices descend from Lessac recordings with commercial restrictions, and the
  Piper project makes no licence grant for voices
  ([Piper engine](https://github.com/OHF-Voice/piper1-gpl),
  [Piper licensing](https://github.com/OHF-Voice/piper1-gpl/blob/main/docs/LICENSING.md)).
  That is a poor fit for a product whose own licence is still undecided and
  which wants permissive, auditable distribution.
- **Speech Dispatcher/system TTS:** a practical zero-model fallback if installed.
  The server is GPLv2, the C client library is LGPL-2.1-or-later, and
  communication is over the SSIP socket, so GPL does not propagate to the client
  ([Speech Dispatcher](https://github.com/brailcom/speechd#licensing)). Using an
  external program avoids linking entirely. Quality/voices vary; it was absent
  on this host; and it is only as local as the configured output module (its
  supported list includes Edge TTS, a network service). The UI must not call it
  "local" without knowing the module.

**UX constraints if TTS is added:** off by default; speak only final assistant
messages on an explicit user action, not tool output or code blocks verbatim;
allow interrupting/stopping; show whether the TTS endpoint is local or remote;
disable or halt TTS while push-to-talk is active to avoid the engine dictating
its own speech back to itself. TTS text is not "redacted" by transcription
settings.

---

## 5. UX for agent voice

### Scope and entry points

Voice should be a text input method for the Agent composer, not a wake-word or
autonomous voice agent. Use a microphone button in the existing composer
footer next to Send (`ui/src/components/AgentPanel.tsx` around the
`agent-composer` section), with a small speech/provider menu. The same backend
state machine can later be triggered by a global shortcut. Every new control
must follow Engine's established command-palette rule and be keyboard
accessible.

### State machine

| State | What the user sees/does |
| --- | --- |
| Disabled / not configured | Mic is disabled with "Set up speech-to-text"; opens voice settings. No device opened at startup. |
| Ready | Mic button, current language, provider badge (local or remote). Remote recording requires an explicit consent checkbox before the button is enabled. |
| Starting | Short "Opening microphone…" state; errors appear immediately. |
| Recording | Clear recording indicator, elapsed timer, input-level meter, Stop and Cancel. No word-level text in the MVP. Auto-stop at the configured limit. |
| Transcribing | "Transcribing with <provider> (local/remote)…", Cancel. The audio has already been sent for a remote provider at this point. |
| Review | Editable transcript with provider/model/local-remote provenance. Insert at cursor/append or Discard; never auto-send. |
| Error | Specific error plus Retry/Discard/settings action. No silent fallback to another provider. |

Recording must be bound to the Agent session/project that was active when it
started. Switching project or agent session while recording should cancel and
discard, not deliver audio or text into the wrong conversation. If the composer
is disabled because the agent is running, the mic should follow that rule
rather than bypass it.

### Push-to-talk and global shortcuts

For MVP, make the mic button click/toggle, with an optional **in-app** shortcut
and hold-to-talk only while the Engine window has focus. Do not use a typing key
(such as plain Space) as the hold trigger.

A true global shortcut is not a safe launch requirement today:

- Tauri's global-shortcut plugin emits Pressed/Released states, but its Linux
  implementation uses `global-hotkey`, whose README lists **X11 only**
  ([global-hotkey](https://github.com/tauri-apps/global-hotkey),
  [open Wayland issue](https://github.com/tauri-apps/global-hotkey/issues/28)).
  Hyprland/Engine's Wayland session would not get the official plugin path.
- The XDG GlobalShortcuts portal defines Activated/Deactivated and is exposed on
  this host through Hyprland; a custom portal integration is feasible. Backend
  coverage varies by compositor and version, and the official Tauri plugin does
  not use it.
- Without a tray or an always-visible recording overlay, a global start while
  Engine is unfocused would give no obvious recording indication. The 0.1 app
  has no tray. Hold-to-talk also requires reliable release events; some
  compositors' portal behavior may differ.

If global push-to-talk is a hard product requirement, reserve a separate
iteration: add an explicit shortcut setting, detect X11 vs Wayland and portal
availability, implement a compact visible overlay/tray state, and test release
handling on each target compositor. Do not ship an X11-only setting in a Wayland
product and call it "global."

### Editing, safety and privacy

- **Edit before send.** Show the transcript in an editable review area. Inserting
  into the composer must not immediately send. The existing Send path—its
  running/disabled logic, remote-chat consent, modes and approval gates—remains
  unchanged. Voice must not gain new agent capabilities.
- **Two distinct privacy decisions.** Sending audio to a remote STT provider is
  a separate act from sending the resulting message to a remote agent. Show both
  clearly: a "voice stays local" badge covers only STT; the agent may still be
  remote. Do not carry a single "remote" toggle across both.
- **Raw audio cannot be redacted.** Engine's current redaction protects captured
  evidence text; it cannot remove secrets from speech before remote STT. Do not
  label remote transcription as private or redacted. Local STT is the only
  way to keep audio on-device. Edit-before-send protects the agent input, not
  the audio upload.
- **Per-recording remote consent must be enforced in Rust**, as `engine-ai`
  does for remote chat (`crates/engine/src/ai.rs` rejects requests without
  consent). A checkbox in JS alone is not a security boundary. Do not persist
  blanket consent in `app_settings`; retain the same per-use spirit as the
  existing agent consent.
- **Local means actual loopback.** Use the existing loopback classifier, bypass
  proxies for those clients, and identify any non-loopback address as remote.
  Never silently fall back from a failed local server to a remote endpoint.
- **Recording indicator and retention.** Show an unmistakable red recording
  state (and, if global PTT is added, a visible state even when unfocused). The
  clip is held only in memory and dropped after transcription/cancel. The
  transcript, once sent, becomes an ordinary persisted agent message; voice
  does not create an audio history. If provenance is recorded, keep it as
  non-secret message metadata, not audio.
- **Language selection.** Offer Automatic plus a profile-supported language. The
  preference belongs in voice settings; the request field depends on the
  provider dialect (§3). When a provider has no language-hint capability, say
  the model auto-detects instead of sending a field it may reject.
- **Offline/online distinction.** Show "Local (offline)" for loopback and
  "Remote (network required)" otherwise. Disable or warn before a remote
  transcription when the app knows it is offline; never attempt a remote call
  after a local failure without asking. "Offline" does not mean the agent chat
  is offline: an agent may still be remote. If both voice and chat are local,
  Engine can work fully offline.
- **Errors.** Distinguish at least: no STT profile; microphone unavailable/busy;
  audio backend failed; sandbox denied (if applicable); recording too short or
  silent; endpoint unreachable; TLS failure; auth rejected; quota/rate limit;
  malformed response; cancelled; timed out. Retry is user-initiated. Do not
  auto-retry audio uploads, because retries have privacy and cost consequences.
- **Accessibility.** Give the mic button a clear name and state, use an
  `aria-live` status for recording/transcribing/errors, return focus to a
  sensible control after review, and make hold-to-talk optional: click-to-toggle
  must always work. Ensure the editable review and provider/language controls
  are keyboard-operable and exposed through the command palette.

### TTS (if added later)

Add a per-message speaker button and a global "Speak agent replies" setting,
both off by default. Speak only final assistant text and allow interrupt. Show
local/remote TTS provenance. Do not auto-play on new messages while the user is
recording or typing.

---

## 6. Recommended MVP architecture

### Data flow

```text
mic ──(cpal input callback)──> bounded frames ──> Engine speech runtime
                                                   │
                                                   ├─> 16 kHz mono PCM16 WAV in memory
                                                   │      (no disk, max 60 s)
                                                   │
                                          consent checked before upload
                                                   │
                         ┌─────────────────────────┴───────────────────────┐
                         │                                                 │
              local loopback STT                              remote STT (rare, explicit)
              (e.g. speech.cpp, whisper.cpp)                   (OpenAI-compatible + key)
                         │                                                 │
                         └──────────────> transcript text <────────────────┘
                                                   │
                              editable voice preview in the webview
                                                   │
                              explicit Insert; existing Send remains separate
                                                   │
                                    existing Agent send/consent/approval path
```

Raw audio crosses only the native audio→Rust boundary. Only a transcript
crosses into the webview. Local STT and agent architecture can stay completely
offline; remote STT and remote chat each retain their own consent path.

### Components and boundaries

- A new pure crate (for example `crates/speech`, package `engine-speech`) with:
  - a validated speech-profile model and dialect/language-hint handling;
  - an async OpenAI-compatible STT client using the existing reqwest/rustls
    stack (enable reqwest's `multipart` feature), with explicit errors, bounded
    input/response sizes, cancellation, no automatic retries and redirect policy;
  - audio conversion (downmix, rubato resample, WAV via hound) with tests;
  - a capture abstraction (`AudioInput`) with a cpal implementation and a
    deterministic fake implementation for CI.
  It must not depend on Tauri. Engine core stays webview-agnostic.
  cpal's audio-thread callback must hand frames to a bounded channel; no
  blocking, inference or disk I/O there.
- A `SpeechRuntime` owned by/held next to `Engine`'s existing `AiRuntime`,
  holding the authoritative recording/transcription state, device and cancel
  handles. Commands begin/stop/cancel; the runtime emits status and transcript
  events. The Tauri layer forwards them to the main window and to an optional
  global-shortcut trigger. Mirror the existing `agent_send`/`Channel` separation
  where it fits, but use one authoritative runtime so a later global PTT and
  the in-window button cannot race.
- No change to `on_permission_request`, CSP `connect-src` or the webview
  capability list for native capture. No microphone permission is added to
  web content. No raw audio is sent over IPC. The existing CSP already allows
  `media-src blob:` for later audio playback, but that is not needed for MVP.
- Add `voice`/`speech` state to the `Capabilities` DTO and the UI capability
  surface, derived from real stored state. It should report "not configured",
  profile/local-remote/state, and capture errors; do not open the microphone at
  startup just to probe capability.

### Configuration and store

Engine's existing patterns to reuse are clear:

- `ai_providers` stores non-secret provider rows with CRUD/default and key
  presence derived from the OS keychain (`crates/store/migrations/0009_ai.sql`,
  `crates/engine/src/ai.rs`; keyring service `dev.engine.ai`).
- `app_settings` is the generic key/value table used by retention and other
  preferences (`crates/store/migrations/0010_retention.sql`,
  `Store::app_setting`/`set_app_setting`).
- API keys are never in SQLite, logs, diagnostics or prompts; a keychain failure
  degrades to process-local storage with an honest UI label.
- Provider-neutral clients live in a separate crate (`engine-ai`), while Engine
  owns orchestration and agent boundaries.

**Recommended data model:**

1. Add migration 0013 with a `speech_profiles` table rather than overloading
   `ai_providers`. STT endpoints have different fields and validation from chat
   providers, and chat and speech defaults should not collide. A minimal table:
   `id`, `name`, `purpose` (`stt`; reserve future `tts`), `kind`
   (`openai_compatible`), `base_url`, `model`, `timeout_ms`, `language_mode`
   (`none`/`language`/`languages`), `is_default`, `created_at_ms`,
   `updated_at_ms`. No key column. Save/delete/default/key commands mirror the
   AI provider flow.
2. Store non-secret user preferences as one versioned JSON value in
   `app_settings`, key `voice.settings`: default speech profile id, default
   language or `auto`, max clip seconds, optional input device id, shortcut
   choice, and TTS off/on later. Validate it on read. Keep remote consent out of
   it.
3. Introduce a separate keyring service (for example `dev.engine.speech`) keyed
   by speech profile id; reuse the session-only fallback and status labels. Do
   not share credential slots with chat providers—different endpoints/scopes
   and separate deletion are safer. (A later convenience can explicitly
   reference an AI credential if product wants it.)
4. Do not add a voice-history/audio table. The transcript becomes the agent
   message the user chose to send. If provenance is wanted, record
   provider/model/local-remote/language in existing message metadata, with no
   secrets. The raw clip has no storage path.
5. Add Tauri commands (names illustrative) for speech profile CRUD, key set/
   clear, profile test, voice settings read/write, capture start/stop/cancel,
   and later TTS playback. Register them with `generate_handler!`; the
   `voice` runtime, not the frontend, is authoritative. The webview only sees
   transcripts/states, not audio bytes. The existing default capability does
   not need to change for native capture. A global-shortcut plugin, if added
   later, needs its own capability grant.

**Profile fields are a protocol contract, not vendor integration.** The first
implementation needs only the OpenAI-compatible batch endpoint. The trait should
make a future local in-process engine or another API an adapter, not a rewrite.
Do not hard-code OpenAI model IDs, endpoints or language-field names in UI or
business logic.

### Optional local engine in this design

- Now (MVP): a loopback `speech_profiles` row pointing at a user-managed local
  server; no download, no auto-start, no model bundle. Show setup help and test
  the endpoint only on explicit action. Store `local` as derived, not a user
  checkbox.
- Later (optional managed engine): a separate `voice.localEngine` settings/
  manager holds the pinned engine version, installed path, model name, file
  size and SHA-256, and the profile it backs. Its install/remove/download flows
  require explicit consent and licence display, reusing the existing
  EmbeddingGemma "download after an explicit action, verify byte lengths and
  SHA-256" pattern. speech.cpp is the current leading candidate; sherpa-onnx
  is the alternative if true streaming/TTS is prioritized. Treat this as a
  separate security/packaging review, not as part of the model-free MVP.

### Tests that make it testable

- **Audio conversion unit tests:** deterministic PCM from 44.1/48 kHz mono and
  stereo, 16/24/32-bit or f32 input, check size/duration/header, clipping,
  resampling length, maximum duration, silence/short-clip rejection. No hardware.
- **STT contract tests:** local loopback mock HTTP server (the `engine-ai` tests
  already use this pattern) verifying multipart fields, endpoint path, optional
  bearer header, JSON parsing, both supported language-hint dialects, timeouts,
  malformed responses, 401/429/5xx mapping, cancellation, no retry after failure,
  and that no request happens at startup or without action.
- **Consent/enforcement tests at runtime level:** remote endpoint is rejected by
  the Engine whenever the request lacks consent; local loopback needs no remote
  consent; a failed local provider never triggers a remote request.
- **State-machine tests:** start/stop/cancel/max-duration/session-switch/error
  transitions, including one active recording at most and cleanup on app close.
- **UI tests (Vitest/RTL, mocked bridge):** no recording until click; disabled
  state without means; remote-consent gating; recording state; review editing;
  insert/discard; no auto-send; errors/retry only by user action; keyboard and
  screen-reader labels; command-palette entries; focus return.
- **Manual/gated:** real microphone capture on Hyprland/PipeWire, X11,
  GNOME/KDE and PulseAudio; packaged `.deb` clean install on Ubuntu 24.04;
  AppImage/RPM smoke launch; optional X11/portal shortcut tests. No microphone
  is available in CI, so these are release gates, not unit gates.
- **Optional engine/model tests:** loopback fake contract only in CI. Real
  model, accuracy and latency tests are opt-in/gated and must record their
  engine/model/hash; no model download in normal CI.

---

## 7. Effort, risks and open decisions

### Rough effort (one engineer familiar with Engine, including tests/packaging)

| Increment | Estimate |
| --- | --- |
| Capture, WAV/resampling, cpal host fallback, packaging deps, deterministic tests | 3–5 days |
| Speech profile crate/client, consent/security rules, playback-independent error handling, contract tests | 3–4 days |
| Store migration/settings/keychain, Engine runtime, Tauri commands/events, capabilities, capability UI | 3–4 days |
| Agent composer UI, review/edit flow, provider/language settings, accessibility, Vitest | 3–4 days |
| Packaging/CI docs, clean-install/manual matrix, SBOM/licence/notices | 2–3 days |
| **Robust MVP total** | **~15–20 engineer-days (3–4 weeks)** |

A narrower ALSA-only capture build and smaller manual matrix could bring the
core to about 10–15 days, at the cost of the reliability issue above. Add-ons:

- Global push-to-talk (X11 plugin and/or Wayland portal, release handling,
  focused/unfocused visibility, compositor matrix): roughly **4–8 days**,
  depending on how much compositor/portal support is promised.
- External local-engine setup docs/connectivity UI: **1–2 days**.
- Managed speech.cpp sidecar with pinned download, verification, licence/update
  handling and supervision: **5–10 days** plus security/packaging review.
- TTS through an existing external endpoint: **3–5 days** for settings, consent,
  playback, stop and tests; system TTS detection adds **2–4 days**. Bundling a
  local neural TTS engine/model is a larger separate project.

### Main risks and mitigations

1. **WebKitGTK/browser capture regression or codec absence** (field reports,
   Ubuntu 24.04 GStreamer 1.24.2, missing plugins). *Mitigation:* native capture;
   no microphone permission in web content; no Web Speech dependency.
2. **Native audio backend/device variety** (ALSA vs PipeWire vs PulseAudio, device
   busy, hot-unplug, sample format). *Mitigation:* cpal native backend features,
   runtime fallback, small backend trait/fake, explicit manual matrix, test
   packaged builds on clean Ubuntu 24.04. Validate the dependency policy impact.
3. **Global shortcut is not a solved Linux problem.** The official plugin's Linux
   backend is X11-only; Wayland portal support varies; unfocused recording lacks
   visibility without a tray. *Mitigation:* in-window MVP; make trigger source a
   separate abstraction; do not promise a global shortcut in the first release.
4. **Privacy overclaim/remote leakage.** Audio cannot be redacted before remote
   STT; keys or audio could leak via redirects/proxies/logs. *Mitigation:*
   per-recording Rust-enforced consent, loopback-only local claims with proxy
   bypass, no redirects, no persistent audio, keyring credentials, explicit
   privacy copy and tests. Never fall back local→remote.
5. **Licence and supply-chain surprises** (Piper GPL/voices; Parakeet CC-BY;
   Vosk mixed model licences; model/API churn; Engine's own licence undecided).
   *Mitigation:* no default model; permissive runtime candidates (MIT/Apache);
   catalogue every model with size/source/licence/hash; add notices/SBOM before
   distribution; avoid bundling GPL TTS.
6. **ASR quality/hallucination** (silence, noise, code identifiers, false
   languages). *Mitigation:* editable review, no auto-send, energy/silence gate,
   duration bounds, per-language hint only where supported, user evaluation on
   real dictation; do not make accuracy promises from vendor benchmarks.
7. **API drift and hidden dialect requirements.** OpenAI's recommended
   transcription model now uses a different language-hint field; local servers
   differ; some endpoints stream with incompatible event formats. *Mitigation:*
   configurable model/fields, profile dialect, contract tests, no streaming
   promise until a provider is verified.

### Decisions the product owner should make before implementation

- Is global push-to-talk a release requirement or a later enhancement? If yes,
  fund the portal/overlay work and name supported compositors.
- Is any local engine management in this release, or is a configured loopback
  endpoint enough? The latter is the recommended MVP.
- Which languages matter? They decide whether a small English Whisper model is
  enough or Qwen3-ASR/Parakeet is needed.
- Is TTS in scope for the same release? If so, it should be a separately
  estimated opt-in endpoint/OS-TTS feature, not an afterthought.
- Will Engine distribute Flatpak? If so, the coarse `--socket=pulseaudio`
  grant and the absence of a per-recording OS prompt need explicit UX review.

### What was not verified here

No real microphone, browser getUserMedia/MediaRecorder, cpal audio stream,
Speech Dispatcher, local STT engine, model download or cloud endpoint was
executed. CPU/GPU latency numbers were not measured. Browser reports are
external field reports; upstream sizes/licenses are as published on 2026-12-20.
These are the main items for a short implementation-time spike on the packaged
Ubuntu 24.04 build.

---

## Source and licence index

Primary sources consulted (all accessed 2026-12-20):

**Engine repository (read-only evidence)**

- `Cargo.lock`: Tauri 2.13.1, wry 0.58.2, webkit2gtk 3.1.0.
- `apps/desktop/src-tauri/capabilities/default.json`: only `core:default`,
  window destroy and dialog open.
- `apps/desktop/src-tauri/tauri.conf.json`: CSP, Linux runtime dependency lists,
  no GStreamer/ALSA/PipeWire dependencies.
- `apps/desktop/src-tauri/src/lib.rs`: command registration and plugin setup;
  no webview permission handler or global-shortcut plugin.
- `crates/store/migrations/0009_ai.sql`, `0010_retention.sql`, `0012_agent.sql`;
  migration list in `crates/store/src/lib.rs`.
- `crates/engine/src/ai.rs` and `crates/ai/src/lib.rs`: provider validation,
  loopback check, remote consent, keyring use, streaming command pattern.
- `ui/src/components/AgentPanel.tsx`: composer and per-message remote consent.
- `ui/src/components/PreviewPane.tsx`: sandboxed preview iframe without
  `allow="microphone"`.
- `docs/release/clean-install-audit.md` and
  `docs/release/2026-12-20-editor-agent-build.md`: Ubuntu 24.04.5/WebKitGTK
  2.52.6 build baseline and declared runtime dependencies.

**Browser / Tauri**

- [Tauri Web Speech discussion #8784](https://github.com/orgs/tauri-apps/discussions/8784)
- [MDN SpeechRecognition](https://developer.mozilla.org/en-US/docs/Web/API/SpeechRecognition)
- [Tauri on_permission_request](https://docs.rs/tauri/latest/tauri/webview/struct.WebviewWindowBuilder.html#method.on_permission_request)
- [wry WebViewBuilder permission handler](https://docs.rs/wry/latest/wry/struct.WebViewBuilder.html#method.with_permission_handler)
- [WebKitGTK 2.50 highlights](https://webkitgtk.org/2025/11/26/webkitgtk-2.50.html)
- [WebKitGTK 2.52 highlights](https://webkitgtk.org/2026/03/18/webkitgtk-2.52-highlights.html)
- [Ubuntu 24.04 gstreamer1.0-plugins-bad 1.24.2](https://packages.ubuntu.com/noble/gstreamer1.0-plugins-bad)
- [WebKit MediaRecorder field report #5730](https://github.com/jfolcini/agaric/issues/5730)
- [Tauri/WebKitGTK MediaRecorder field report #9543](https://github.com/unslothai/unsloth/issues/9543)

**Linux audio, shortcuts, packaging**

- [cpal](https://github.com/RustAudio/cpal), [rodio](https://github.com/RustAudio/rodio)
- [Flatpak sandbox permissions](https://docs.flatpak.org/en/latest/sandbox-permissions.html)
- [Tauri global shortcut plugin](https://v2.tauri.app/plugin/global-shortcut/)
- [global-hotkey (Linux X11 only)](https://github.com/tauri-apps/global-hotkey)
- [global-hotkey Wayland issue #28](https://github.com/tauri-apps/global-hotkey/issues/28)
- [XDG GlobalShortcuts portal](https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.GlobalShortcuts.html)

**STT**

- [OpenAI file transcription](https://developers.openai.com/api/docs/guides/speech-to-text)
- [whisper.cpp](https://github.com/ggml-org/whisper.cpp) and
  [model list](https://github.com/ggml-org/whisper.cpp/blob/master/models/README.md)
- [whisper-rs (Codeberg)](https://codeberg.org/tazz4843/whisper-rs)
- [speech.cpp](https://github.com/nyosegawa/speech.cpp) and
  [models/licences](https://github.com/nyosegawa/speech.cpp/blob/main/docs/models.md)
- [Qwen3-ASR-0.6B](https://huggingface.co/Qwen/Qwen3-ASR-0.6B)
- [faster-whisper](https://github.com/SYSTRAN/faster-whisper) and
  [speaches](https://github.com/speaches-ai/speaches)
- [Vosk](https://github.com/alphacep/vosk-api) and
  [Vosk models/models licences](https://alphacephei.com/vosk/models)
- [sherpa-onnx](https://github.com/k2-fsa/sherpa-onnx) and
  [Rust API](https://k2-fsa.github.io/sherpa/onnx/rust-api/index.html)
- [NVIDIA Parakeet TDT 0.6B v3](https://huggingface.co/nvidia/parakeet-tdt-0.6b-v3)

**TTS**

- [Piper engine](https://github.com/OHF-Voice/piper1-gpl) and
  [voice licensing](https://github.com/OHF-Voice/piper1-gpl/blob/main/docs/LICENSING.md)
- [Kokoro](https://github.com/hexgrad/kokoro) and
  [Kokoro-82M model card](https://huggingface.co/hexgrad/Kokoro-82M)
- [speech.cpp Qwen3-TTS](https://github.com/nyosegawa/speech.cpp/blob/main/docs/models/qwen3-tts.md)
- [Speech Dispatcher](https://github.com/brailcom/speechd#licensing)
- [OpenAI text to speech](https://developers.openai.com/api/docs/guides/text-to-speech)
