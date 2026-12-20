# Agent voice: implementation, tests and live check

> Status: the voice increment on branch `build/engine-0.1` (2026-12-20)
> implements both native dictation and explicit read-aloud. Dictation was
> implemented first, as requested. The research and recommendation history is
> in the [voice research](2026-12-20-voice-research.md); the user's decision to
> add both functions supersedes that memo's "defer TTS" recommendation.

## Scope and user decisions

- Dictation into the Agent composer, with an editable transcript review and an
  explicit **Insert** action. Nothing is sent automatically.
- Read-aloud of final assistant replies, started by an explicit per-message
  button. Tool output and code blocks are not read aloud.
- Native capture in Rust, a user-configured OpenAI-compatible speech endpoint,
  no bundled speech model, and no raw-audio history.
- Remote speech endpoints require explicit per-use consent enforced in Rust.
  Local endpoints are distinguished by a loopback URL check, not by a profile
  name.
- No global push-to-talk shortcut in this increment. The in-app Agent button
  and the command palette expose dictation.
- An input backend selector (Automatic, and each available PulseAudio or ALSA
  backend) is offered. Native PipeWire was removed from the final packaged
  feature set because its libspa-sys bindgen stage could not be built against
  Ubuntu 24.04's PipeWire 1.0.5 headers; PipeWire desktops use the PulseAudio
  compatibility server. The selector was added after the live check found a
  monitor-capture problem on the development PipeWire host (recorded below).

## Implementation

### Rust crate `engine-speech`

New crate [`crates/speech`](../../crates/speech), package `engine-speech`:

- `src/capture.rs`: cpal 0.18.2 input capture with the `pulseaudio` feature and
  the default ALSA backend; native PipeWire is not compiled (see Packaging
  update). The capture worker thread owns the cpal stream; the
  audio callback downmixes to mono and pushes bounded samples into a channel.
  The worker converts duration, stops at 60 seconds, and imposes no disk
  retention. Device enumeration and explicit backend selection are exposed.
  Transient `Xrun`, `RealtimeDenied` and `DeviceChanged` stream errors do not
  end a recording; other stream errors are surfaced by name.
- `src/audio.rs`: bounded length, silence and minimum-duration checks, target
  16 kHz mono resampling with rubato 0.16.2, and PCM16 WAV encoding with hound
  3.5.1. WAV is produced in memory.
- `src/client.rs`: OpenAI-compatible multipart
  `POST {base}/audio/transcriptions` (`file`, optional `model`, optional
  `language` or `languages` dialect, `response_format=json`) and JSON
  `POST {base}/audio/speech` (`input`, optional `model`, `voice` and
  `response_format`). The client accepts `http(s)` URLs without credentials,
  query or fragment; loopback endpoints bypass ambient proxies; redirects are
  not followed; response bodies are bounded; 401/403 and 429 are classified for
  the UI. API keys are optional and are read from
  `ENGINE_SPEECH_API_KEY` and `ENGINE_TTS_API_KEY`; they are never stored in the
  project database or exposed to the webview.
- Unit tests cover WAV format, resampling length/level, URL validation,
  multipart field names, the singular/plural language dialects, bearer headers,
  TTS JSON, and auth/rate-limit classification.

### Engine runtime

[`crates/engine/src/voice.rs`](../../crates/engine/src/voice.rs) adds a
`VoiceRuntime` and a `voice.settings.v1` JSON setting in the existing
`app_settings` table. The setting contains one STT endpoint and one TTS
endpoint (base URL, optional model, language hint mode/code, optional TTS voice
and wav/mp3 format, input backend and optional input device). There is no
secret in this JSON.

- `voice_status` does not open a microphone or make a speech request. It reports
  configuration, loopback status, API-key environment presence, recording
  state, the 60-second limit and available input backends.
- `voice_settings`/`set_voice_settings` validate and normalize settings.
- `voice_devices` lists input devices for the selected backend.
- `voice_start_recording` enforces remote STT consent before opening the
  microphone. It snapshots the STT settings for that recording and starts the
  capture worker.
- `voice_stop_recording` stops the worker, converts the in-memory samples to a
  16 kHz mono WAV, uploads to the configured STT endpoint, and returns transcript
  text, duration, device, local/remote provenance and dropped-frame count. Raw
  audio is dropped after the request; there is no retry loop.
- `voice_cancel_recording` stops and discards an active capture.
- `voice_speak` enforces remote TTS consent, filters fenced code and inline code
  markers from the text, calls the configured TTS endpoint and returns bounded
  base64 audio and its MIME type.
- A recording never falls back to a different endpoint after a local failure.
  Remote consent is per recording/read-aloud and is not persisted.

A recording state guard prevents two concurrent captures. The UI cancels on
tab/pane deactivation and project changes; the runtime's drop guard stops the
worker on application teardown.

### Tauri commands and UI

New commands: `voice_status`, `voice_set_settings`, `voice_devices`,
`voice_start_recording`, `voice_stop_recording`, `voice_cancel_recording` and
`voice_speak`. They are registered in the desktop shell alongside the web-access
commands.

The Agent panel now has:

- a **Voice** status row with STT/TTS local or remote status and a settings
  dialog entry;
- a `VoiceSettingsDialog` with STT/TTS endpoints, model/voice/language fields,
  input backend and device selection, local/remote warnings and an explanation
  of the remote data path;
- a **Dictate** button, an unmistakable recording status with a timer, the
  affected device, the 60-second limit and a **Cancel** action;
- a per-recording remote-STT consent checkbox when the configured STT endpoint
  is remote;
- an editable **Voice transcript** review with local/remote provenance,
  duration, device, dropped-frame reporting and explicit **Insert**/**Discard**
  actions. Insert appends to the composer text and never sends;
- explicit **Read aloud** buttons on final assistant messages, with a
  **Stop** state, a remote-TTS confirmation and no reading of tool calls or code
  blocks;
- UI cancellation when the Agent tab or Source & Editing pane is hidden, plus
  session, new/delete and mode controls disabled while a recording or
  transcription is in progress. The webview read-aloud path stops other
  playback through a shared stop event.

The Agent composer's Send action is disabled while a capture, transcription or
review is active. The transcript is session-scoped in the UI and is only
shown when the selected session matches.

## Tests

- `cargo test -p engine-speech`: **8 passed**.
- `cargo test -p engine --lib voice::tests`: **2 passed**.
- `cargo test -p engine --test voice`: **4 passed** (settings persistence and
  validation, remote capture/TTS consent, local TTS request and fenced-code
  omission).
- `cargo fmt --all -- --check`: pass.
- `cargo clippy -p engine-speech -p engine --all-targets -- -D warnings`: pass.
- `pnpm exec tsc -b`: pass.
- `pnpm lint`: 0 errors and the four pre-existing warnings in unrelated files;
  no new warnings.
- `pnpm exec vitest run`: **252 passed** across 38 files at the voice increment;
  the final branch gate is 41 files / 268 tests. Voice coverage includes the
  dialog, backend/device reload, recording and transcription, remote consent,
  tab deactivation, read-aloud controls and `speakableText`.

The Rust transport tests use local test servers and verify the actual multipart
and JSON request shapes, not just helper functions.

## Live check (real window, virtual microphone)

The live check used the debug host build, Xvfb/Openbox on display `:98`, the
host's PipeWire 1.6.12 with the PulseAudio compatibility socket, and the
worktree debug binary. The machine has no physical microphone, so the capture
path was exercised with a temporary PipeWire null sink and a 3-second
48 kHz stereo test tone. A scripted local speech endpoint stood in for a real
model; STT/TTS model quality is not claimed. The project, AI provider and agent
session were seeded from the earlier agent live check, and no AI turn was sent
for this voice check.

Evidence files:

- [Voice settings with PulseAudio and the virtual monitor](screenshots/2026-12-20-voice-settings-pulseaudio.png)
- [Recording state during the first automatic/PipeWire attempt](screenshots/2026-12-20-voice-recording-pipewire-attempt.png)
- [Editable transcript review](screenshots/2026-12-20-voice-transcript-review.png)
- [Transcript inserted into the composer without sending](screenshots/2026-12-20-voice-transcript-inserted.png)
- [Read-aloud control on a final assistant message](screenshots/2026-12-20-voice-read-aloud.png)

### First attempt: Automatic/PipeWire monitor

The seeded settings selected the default host and the null-sink monitor. The
Engine opened the stream, displayed `Voice: recording` and the recording timer,
but the cpal PipeWire host reported `DeviceNotAvailable: Device disconnected`
when the test tone played. Stopping therefore failed with:

```text
speech failed: could not use the microphone: Device disconnected
```

No STT request was made. The app now offers explicit backend selection, and
the two hosts were compared on the same machine:

```text
PipeWire:   default_input, engine_voice_live, ...
PulseAudio: Monitor of engine_voice_live, Monitor of ...
```

### Successful attempt: PulseAudio monitor

The settings were changed to **PulseAudio** and **Monitor of
engine_voice_live**, then saved from the dialog. After starting dictation and
playing the 3-second tone, Stop produced an editable transcript in the Agent
composer. The fake STT server recorded:

```json
{"path":"/v1/audio/transcriptions","fields":{"response_format":"json"},"files":{"file":{"filename":"voice.wav","bytes":71042}},"wav":{"rate":16000,"channels":1,"width":2,"frames":35499,"duration_seconds":2.219,"peak":0.2011},"authorization":false}
```

The server received a valid 16 kHz mono PCM16 WAV with a non-silent peak. The
transcript was edited in the review field and inserted into the composer. The
agent message count for the selected session remained **4**, so no message was
sent automatically.

Read-aloud was then triggered on the final assistant message. The fake TTS
server recorded:

```json
{"path":"/v1/audio/speech","request":{"input":"Updated src/app.js for the packaged restore check.","response_format":"wav"},"wav_bytes":19244}
```

The WebView then created a real audio stream, observed with
`pactl list short sink-inputs`:

```text
277 51 271 PipeWire s16le 1ch 16000Hz
```

The short 440 Hz test tone returned from the scripted endpoint was therefore
played by the app (not only returned as base64). The app log contained no voice
errors during the recording, transcription or read-aloud steps.

The Xvfb-hosted process emitted a GDK `BadDrawable` warning when its window was
closed with xdotool after the checks. That warning is an X11/Xvfb harness
artifact of the window teardown and did not occur during the voice operations;
the packaged clean-install/real-window gate remains the release check.

## Packaging update: native PipeWire removed

The final Ubuntu 24.04 package build could not compile the native PipeWire
branch of cpal: `libspa-sys`'s bindgen stage failed while parsing Ubuntu's
PipeWire 1.0.5 headers, including with LLVM 18, LLVM 23 and explicit libclang
resource paths. The host development build had compiled against the newer host
PipeWire headers. To keep the voice feature packageable and honest, the final
compiled feature set is cpal `pulseaudio` plus the default ALSA backend. On
PipeWire desktops the PulseAudio compatibility server is the supported path,
which is exactly the successful path in the live check below. The native
PipeWire host is no longer offered by the packaged app; the development attempt
is preserved in the live-check history because it explains the explicit backend
selector. No libpipewire runtime dependency is shipped.

## Deliberate limits and external decisions

- **No real microphone test on this host.** Capture was verified through a
  virtual PulseAudio-backed monitor. The automatic PipeWire path was not
  verified for a physical microphone here.
- **No real speech model evaluation.** The live check used a scripted endpoint.
  The installed local speech.cpp server was not started for this check. Model
  quality, latency and language hints remain deployment-specific.
- **Remote API keys are environment-only.** The UI does not yet write speech
  keys to the OS keychain. Use `ENGINE_SPEECH_API_KEY` and
  `ENGINE_TTS_API_KEY` for remote endpoints that need a bearer token. Local
  endpoints with no key are fully usable.
- **One STT endpoint and one TTS endpoint.** Multiple named speech profiles are
  not implemented; the selected endpoints are in one settings JSON object.
- **Batch dictation, not streaming.** A visible timer is shown; a live input
  level meter and streaming word-by-word transcription are not implemented.
- **No global shortcut.** The app-internal button and command palette are the
  entry points. Global push-to-talk and OS keychain integration remain external
  follow-ups.
- **No automatic read-aloud.** A global "speak every reply" preference is not
  implemented; every read-aloud is an explicit user action.
- **TTS playout is local to the webview.** The native side returns bounded audio
  bytes; the webview owns play/stop. Interrupting a network fetch or an in-flight
  STT request after Stop is not supported; the request is one shot.
- **Packaging and SBOM.** The final package, clean-install check, refreshed
  SBOM/notices and dependency updates are recorded in the
  [final branch build note](../release/2026-12-20-engine-0.1-final-build.md).
  The native PipeWire feature removal is described above; ALSA and
  D-Bus are the Linux native runtime dependencies for the shipped voice/keyring
  features. `cpal`, PulseAudio (pure-Rust protocol client), ALSA, `hound` and
  `rubato` are in the SBOM and notices.
