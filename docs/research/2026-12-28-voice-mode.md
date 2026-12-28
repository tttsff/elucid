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
