# Changelog

All notable changes to Elucid are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- **Literal find-and-replace** in the project search: search literally, review
  the match/file plan, apply through the shared dirty-buffer guard, and undo
  in-session (match case and whole word supported; regex/hybrid never replace).
- **Markdown preview** in the editor: an Edit/Preview toggle for `.md`/`.mdx`
  files with GFM tables, code blocks, validated external links, project-relative
  links that open in the editor, and local images through the safe media
  reader.
- **Changes (read-only Git)** sidebar view in the editor: opt-in per-project
  trust, branch and changed-file list from `git status --porcelain=v2`, and the
  selected file's diff. Elucid never runs Git writes.
- **TinyASR speech-to-text**: local, in-process speech recognition for voice
  mode (75 languages, ~78 MB default language packs, sha256-verified download
  from `TelegramMessenger/TinyASR`), with automatic language detection.
- **Models & AI dialog** (opens on first run and from the start screen):
  one-click downloads and model links for EmbeddingGemma 2, MiniCPM-o 5.5 and
  TinyASR; one-click local voice setup; provider presets for Anthropic, OpenAI,
  Google Gemini, OpenRouter, Ollama, LM Studio, llama.cpp/Strata and custom
  OpenAI-compatible endpoints with OS-keychain API keys and connection test.
- **One-click voice mode**: entering voice mode starts the local voice engine
  when it is stopped; "Set up local voice" prepares everything in one action.
- **Open project from the command line**: `engine-desktop /path/to/project` (or
  `--project <dir>`), plus macOS "Open with" folder events while running.
- **Recent projects** on the start screen (one click to reopen, removable).
- New command-palette entries: Models & AI, Open voice mode, Voice setup.
- **macOS support** for screen capture (`screencapture`), opening links/paths
  (`open`) and `llama-omni-server` lookup; macOS guide in `docs/macos.md`.
- Open-source project files: MIT `LICENSE`, `CONTRIBUTING.md`,
  `CODE_OF_CONDUCT.md`, `SECURITY.md`, issue/PR templates and a release
  workflow.

### Changed
- Typography floor: every explicit UI font size is now at least 11 px (the
  shared label size), so metadata, badges and hints are legible on HiDPI and
  low-DPI displays alike.
- Voice model context raised from 32k to **65,536** tokens (existing installs
  migrate automatically) so long conversations are not cut off.
- Long text-to-speech replies are split into sentence chunks and joined, so
  long answers are spoken completely instead of being truncated.
- AI explanation history previews clamp to two lines with an ellipsis.
- Search overlay placeholder/status copy polished.

### Fixed
- Workspace passes `cargo fmt --all --check` and
  `cargo clippy --workspace --all-targets -- -D warnings` cleanly.
- Dialog layouts no longer overflow horizontally (model cards stack inside the
  Models & AI dialog).

## [0.1.0] - 2026-12-30
- Initial public baseline: code understanding (UCM, indexing, search with
  optional EmbeddingGemma 2), run plans and preview with browser recorder,
  runtime adapters (JVM/Spring/React), AI explanations and agent, native API
  workspace, editor and multi-tab terminal, test explorer, keyboard-first UI
  with command palette and keymaps, themes, local retention/diagnostics, and
  local voice mode (MiniCPM-o 5.5).
