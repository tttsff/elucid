# Elucid voice mode — 2026-12-28

## User flow

The app keeps the existing project workspace and adds a **Voice mode** switch in
the top bar plus a **Talk to Elucid** card next to project onboarding on the
start screen. Voice mode provides:

- AI provider selection from the existing paid/local provider registry.
- Model selection with provider updates through the existing save-provider API.
- Local speech.cpp STT/TTS or remote speech with explicit consent.
- Push-to-talk recording, transcript editing and text fallback.
- Wake-word checking for recorded commands, safety-gate approval for risky
  actions, stop/cancel and undo-last controls.
- Streaming AI answers with optional spoken output.

## Repository comparison

TerpPilot and Benson were reviewed for wake-word listening, local/cloud speech,
streaming actions, skills/routines, privacy masking, approvals and MCP. The
voice mode reuses Elucid's existing provider, speech and NOCA safety/audit
infrastructure rather than introducing a second runtime.

## Verification

Voice runtime and component tests, the complete UI suite (863 tests), production
build and accessibility checks pass. Live start-screen and voice-mode checks were
also performed through AT-SPI and screenshots. Full Rust workspace tests and workspace clippy also
pass. No model, speech runtime or API credential is bundled.

## Design review

Reviewed `popular-web-designs` and `claude-design`, plus Vercel/Geist's public
design guidance. Kept the top bar icon-only as before, moved the prominent
choice to the start screen, and split voice mode into provider/speech and
command sections using the app's existing section, panel, field and focus
tokens. Live AT-SPI checks opened both the start card and voice mode; the full
UI suite and production/package builds pass.

## Compact desktop voice mode and final verification

The active voice mode now replaces the workspace and status bar with a single
56px voice topbar. The normal voice setup remains a separate step so provider,
model and speech endpoints can be checked before activation. The desktop window
is transparent outside the topbar, and pointer events pass through the empty
area so the desktop remains visible and usable. A native `voice_window_mode`
command also requests compact geometry and restores the workspace geometry on
exit; tiled window managers may retain their own geometry without changing the
visual result.

The start screen uses two balanced workspace cards, with separate **Open voice
mode** and **Configure voice** actions. Agent and voice-setup Send actions use a
compact 28px style.

Final checks:

- UI: 105 files / 864 tests passed; TypeScript, production build and lint passed
  (33 pre-existing warnings, no errors).
- Desktop: 25 tests passed; release build passed.
- Live AI: Elucid's `Local Nano` provider at `127.0.0.1:8086/v1` returned `391`
  for the 17 × 23 test.
- Live local voice: speech.cpp on `127.0.0.1:8099/v1` generated a WAV command
  with Qwen3-TTS-12Hz-1.7B-CustomVoice; Qwen3-ASR-0.6B transcribed it as
  `Elucid. What is seventeen times twenty-three? Cousin Ruth, only the number.`;
  Nano answered `391`.
- Live app: compact topbar shows `Local Nano` and `Ready · microphone`; native
  recording changes the action to `Stop recording` and stops cleanly.
- Screenshots: `/home/elam/tmp/elucid-final-start.png`,
  `/home/elam/tmp/elucid-final-voice-setup.png`,
  `/home/elam/tmp/elucid-final-voice.png` and
  `/home/elam/tmp/elucid-final-voice-recording.png`.
