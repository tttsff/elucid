# Elucid

[![CI](https://github.com/tttsff/elucid/actions/workflows/ci.yml/badge.svg)](https://github.com/tttsff/elucid/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-c7f56b.svg)](LICENSE)
[![Latest release](https://img.shields.io/github/v/release/tttsff/elucid?include_prereleases&label=release)](https://github.com/tttsff/elucid/releases)
[![Platforms](https://img.shields.io/badge/platforms-Linux%20%C2%B7%20macOS-8b97aa.svg)](#quick-start)

Elucid is a local-first desktop tool for seeing what actually happens when you use a project: from a UI event through the network and backend code to data, side by side with the source. It also brings an AI explanation layer, a coding agent, a native API workspace and hands-free local voice mode — on **Linux and macOS**.

[Features](#features) · [Screenshots](#screenshots) · [Quick start](#quick-start) · [Models & AI providers](#models-voice-and-ai-providers) · [Development](#install-and-build) · [Contributing](CONTRIBUTING.md) · [License](#license)

![Elucid workspace: Story, source and preview side by side](docs/screenshots/workspace.png)

## Features

- **See a real action end to end.** Open a project, start it in one click (or with a custom manual command) and click in the embedded preview. Elucid records the browser action, network calls, backend spans (OTLP, JVM/Spring, React adapter) and database/SQL steps, then shows them as a Story beside the exact source lines.
- **Search and understand the codebase.** Hybrid semantic search with EmbeddingGemma 2 (optional download; BM25, literal and regex search always work), literal find-and-replace with review and in-session undo, structure/architecture overview, Quick Open and optional LSP.
- **Edit, run and test.** Read-only source view with Shiki highlighting, file explorer and editor (CodeMirror) with safe saves, Markdown preview, a read-only Changes (Git) view with opt-in trust and Git gutter marks, a multi-tab terminal workspace with restorable history, Test Explorer (Vitest/JUnit) and session logs/restart/stop.
- **AI where you want it.** Any provider: Anthropic, OpenAI, Google Gemini, OpenRouter, Ollama, LM Studio, llama.cpp/Strata or a custom OpenAI-compatible endpoint. Explain actions/steps/files with citations, or hand work to a coding agent with per-action approvals and session-wide undo. API keys live in the OS keychain.
- **Hands-free voice mode.** A compact always-on-top voice bar: local speech-to-text with TinyASR, the local MiniCPM-o 5.5 omni model (see the screen, answer, speak), or any API provider. Approvals are read aloud, long answers are spoken in full, and the voice context is 65,536 tokens.
- **Native API workspace.** Build HTTP requests with variables and secrets, import OpenAPI specs, browse docs and history, with explicit consent before contacting a new origin.
- **Local plugins and remote hosts.** A small plugin catalog in the session daemon: add a `plugin.json` manifest, grant only the capabilities you trust, enable it and run its commands (also in the command palette) — see `fixtures/plugin-example/plugin.json`. Remote hosts are paired by pinning their SSH host key, verified through the system `ssh` client with strict host-key checking; revoke at any time. Both catalogs persist in the daemon data directory.
- **Multi-tab terminal with restorable history.** Shell tabs with search and safe links; with "Remember terminal history" on, closed/idle sessions are saved locally (bounded, 7-day expiry) and offered as a searchable, read-only view that can open a fresh shell.
- **Keyboard-first and accessible.** Command palette for everything, remappable keymap, dark/light/high-contrast themes, focus-trapped dialogs and an axe-core accessibility suite.
- **Local and private by default.** Data stays on your machine; captured values are off by default and redacted at capture time; remote endpoints require explicit consent; model downloads are sha256-verified.

## Screenshots

| Start screen | Models & AI |
| --- | --- |
| ![Start screen](docs/screenshots/start.png) | ![Models & AI dialog](docs/screenshots/models-and-ai.png) |

| Voice setup (TinyASR + MiniCPM-o) | Compact voice mode |
| --- | --- |
| ![Voice setup](docs/screenshots/voice-setup.png) | ![Compact voice topbar](docs/screenshots/voice-mode.png) |

## Quick start

### Run the app (Linux / macOS)

Prebuilt bundles are attached to GitHub releases when a version tag (`v*`) is pushed: `.deb`, `.rpm`, AppImage, Arch source and macOS `.app`/`.dmg` (built by CI in `.github/workflows/ci.yml`). Download the on-device models you want inside the app — **Models & AI** opens on first run (and from the start screen) with one-click downloads, model links, provider presets and **Set up local voice**.

### Install with curl

Linux (x86_64) and macOS (Apple Silicon):

```sh
curl -fsSL https://raw.githubusercontent.com/tttsff/elucid/main/scripts/install.sh | sh
```

The script downloads the latest release, verifies its SHA-256 against the release's `SHA256SUMS`, installs the AppImage payload under `~/.local/share/elucid/` (Linux) or the `.app` bundle into `~/Applications` (macOS), clears the quarantine flag on the unsigned macOS build for that app only, and adds an `elucid` command to `~/.local/bin`:

```sh
elucid            # start Elucid
elucid update     # download and install the latest release
elucid --version  # print the installed version
elucid --help     # usage
elucid uninstall  # remove the app and the command
```

Set `ELUCID_VERSION=v0.1.0` to pin a release, `ELUCID_DIR` (command directory), `ELUCID_DATA_DIR` (Linux payload) or `ELUCID_APP_DIR` (macOS applications) to change locations, or `ELUCID_REPO=owner/repo` when installing from a fork. Intel Macs and Linux arm64 build from source (see below). The `.dmg`, `.deb`, `.rpm`, AppImage and Arch source are also attached directly to each release page.

### Build from source

Prerequisites: Rust 1.100.1, Node.js 24+ and the Tauri 2 prerequisites ([details](#prerequisites)):

```sh
npm ci --prefix ui
npm --prefix ui run build
cargo run --release -p engine-desktop
```

Open a project from the command line (or with macOS "Open with"):

```sh
engine-desktop /path/to/project
engine-desktop --project /path/to/project
```

macOS specifics (Metal build of `llama-omni-server`, permissions, data paths) are in [docs/macos.md](docs/macos.md); local voice details are in [docs/local-omni-voice.md](docs/local-omni-voice.md).

## Project status

Elucid is at **0.1.0**, released under the [MIT License](LICENSE). Development milestones M0–M5, the workspace increments and the voice/model work are implemented and tested on Linux; macOS builds are produced by the CI matrix and signing/notarization remains an external release dependency. See the [0.1 release notes](docs/release/2026-12-19-engine-0.1.md) and [CHANGELOG.md](CHANGELOG.md).

<details>
<summary>Detailed engineering status (M0–M5)</summary>

Elucid is the visible product name for the Engine 0.1 codebase. The repository, Rust crates, package and binary names (`engine-bin`, `engine-desktop`), app identifier (`dev.engine.desktop`), project workspace folder (`.engine/`), desktop-entry filenames and historical records retain Engine for compatibility; the package version remains 0.1.0. The window title, in-app brand and all four Linux desktop-entry display names (deb, rpm, AppImage, pacman) use Elucid.

Elucid is a local-first desktop tool for seeing what actually happens when you use a project: from a UI event through the network and backend code to data, side by side with the source. The engine core is Rust. The visible interface is a TypeScript UI inside a Tauri desktop app. The longer-term design adds framework-independent code understanding, search, runtime adapters and AI explanations.

**Status: Engine 0.1 is complete to the extent available in this environment. M0, M1A, M1B, M1C and M1D are implemented and tested. M3 (evidence and runtime adapters, including the JVM extension/Spring/React onboarding) is complete and reviewed (single final OCR review; all high findings and the important medium findings addressed, remaining limitations recorded in the M3 plan), and M2 (run system and preview) is complete and reviewed: evidence-backed run plans with explicit confirmation and a concrete changed-detection diff, supervised multi-node sessions with readiness, logs, crash/restart/stop, Kiri Compose ownership, the loopback all-method and WebSocket preview proxy with browser recorder injection, origin-bound trace propagation, a live capability DTO, terminal commands recorded as command/process Actions with Stop and a 600 s bound, the plan/session/terminal UI with a startup error surface, the web-sql detected-plan acceptance path and the M2 documentation. M1B's, M1C's, M1D's and M2's single final whole-branch reviews are complete with all Important findings fixed. M4 (AI explanations, provider profiles/keys/consent/citations/history, command palette/keymap/remapping, themes, retention/pruning/diagnostics) received its single final OCR review with all critical/high and important medium findings fixed; its remaining exit audit is closed (the command palette exposes every visible Engine screen control, and the full accessibility/layout and all-view both-theme audit, with its accepted boundaries, is in the [accessibility audit](docs/release/accessibility-audit.md)); the first-run welcome, component gallery, focus-visible/theme-entry pass and axe-core dialog audit were added after the review. M5 (release packaging/docs) is complete to the extent available: the current Linux x86_64 `.deb`, `.rpm`, AppImage and Arch pacman source/PKGBUILD bundles (with the pinned JVM agent/extension resources) were rebuilt in Ubuntu 24.04.5 from post-review source through `0fcdcec` with refreshed SBOMs; the `.deb` passed a repeated apt clean install and a keyboard-driven launch/project-open/manual-start-stop/close lifecycle in the dedicated Ubuntu 24.04.5 rootfs ([clean-install audit](docs/release/clean-install-audit.md)); current AppImage and RPM application binary starts, package resources and representative fix canaries were verified. Earlier host-built packages were launched and keyboard-driven on Hyprland 0.57.2 Wayland (command palette, theme cycle, dialogs); the extracted `.rpm` layout and AppImage also launched and rendered. Third-party notices, a validated CycloneDX SBOM and the OpenTelemetry agent licence report are bundled under `notices/`, and `cargo-deny` plus both npm audits pass; AUR publication (a public source URL in the PKGBUILD), macOS packaging and signing, and the other external distribution items remain; the killed-Engine/relaunch cleanup and crashed-project-process restart paths were verified. The final review was partial (report: 6 of 165 selected items failed; `review_limit_reached` warnings); its non-bug backlog is accepted as known 0.1 limitations (see the release notes).** The M0 path proves one complete path:

- open a local project and seed a Universal Code Model (UCM)
- run one manually configured process
- load the project through a loopback preview proxy that injects a browser recorder
- receive OTLP/HTTP JSON and browser evidence
- assemble one Action from W3C trace context and build a source-linked Story
- show the Story and highlighted source in a minimal Tauri desktop UI
- open the preview in the system browser and stop the session cleanly

The app now has the AI explanation layer, command palette/keymap/remapping, themes and local retention/diagnostics. M5 (release packaging, installers, release docs and final 0.1 acceptance) is complete to the extent available; tray and automatic updates were not part of the approved 0.1 scope, and macOS signing/notarization is an external credential dependency. Read the approved [M0 plan](docs/superpowers/plans/2026-12-19-m0-walking-skeleton.md), the [M1A code-understanding plan](docs/superpowers/plans/2026-12-19-m1a-code-understanding-foundation.md), the [M1B index-lifecycle plan](docs/superpowers/plans/2026-12-19-m1b-index-lifecycle-and-structure.md), the [M1C optional-LSP plan](docs/superpowers/plans/2026-12-19-m1c-optional-lsp-provider.md), the [M1D search plan](docs/superpowers/plans/2026-12-19-m1d-search-and-embeddings.md), the [M2 run-system and preview plan](docs/superpowers/plans/2026-12-19-m2-run-system-and-preview.md) and the [technology review](docs/research/2026-12-19-technology-review.md) for the reasoning and tradeoffs. Release status and limitations are in the [0.1 release notes](docs/release/2026-12-19-engine-0.1.md); the completed accessibility/layout and theme audit is in the [accessibility audit](docs/release/accessibility-audit.md); third-party notices, license reports and SBOMs are in [third-party notices](docs/release/third-party-notices.md).

</details>

## Models, voice and AI providers

Elucid runs on-device models for code search (EmbeddingGemma 2), local voice
(MiniCPM-o 5.5: chat, speech, vision) and speech-to-text (TinyASR, 75 languages),
and can also use any hosted API (Anthropic, OpenAI, Google Gemini, OpenRouter) or
local OpenAI-compatible server (Ollama, LM Studio, llama.cpp/Strata). The
**Models & AI** dialog opens on the first run (and from the start screen) with
download buttons, model links and one-click local voice setup. Model download
links and Linux/macOS notes are in [local omni voice](docs/local-omni-voice.md):

- EmbeddingGemma 2: <https://huggingface.co/google/embeddinggemma-2>
- MiniCPM-o 5.5: <https://huggingface.co/openbmb/MiniCPM-o-5_5-gguf>
- TinyASR: <https://huggingface.co/TelegramMessenger/TinyASR>

## Post-0.1 workspace increments (phases 1, 2A and the final Task 10 Test Explorer build)

Beyond the delivered 0.1 baseline, branch `build/engine-0.1` contains the
editor/agent workspace as a local, tested and packaged extension. The original
0.1 packages do not contain this work; the [post-baseline editor/agent
package](docs/release/2026-12-20-editor-agent-build.md) and the [earlier final
branch package](docs/release/2026-12-20-engine-0.1-final-build.md) remain the
earlier records. The branch now also contains workspace
focus/onboarding/source-navigation, opt-in Obscura web access, native agent
voice, a native API workspace with OpenAPI docs/import, Quick Open, the Story
source fallback, Elucid visible branding, the phase 1 **one-click launcher**
— `Choose project → Start` with a detected-plan card, `Customize launch` for
plan details or a manual command, and session/preview panels that appear only
after a start — and the phase 2A **multi-tab terminal workspace** — a
resizable bottom panel with multiple PTY tabs (search, safe links, shell
integration, cwd inheritance) whose views stay mounted across close/reopen —
phases 1 and 2A of the
[Elucid workspace program](docs/superpowers/specs/2026-12-21-elucid-workspace-program-design.md)
per the [one-click launcher design](docs/superpowers/specs/2026-12-21-one-click-launcher-design.md)
and the [terminal workspace design](docs/superpowers/specs/2026-12-21-terminal-workspace-design.md).
The phase 2B **Test Explorer** adds the Tests view and tree, gutter/inline
markers and source navigation, the Test Results tab with Run All/File/Selected/
Rerun Failed/Stop, Engine-managed Watch and capability-gated Coverage, the
Vitest/Cargo/CTRF providers and the approval-gated agent test tools, plus the
accepted topbar/statusbar and workspace-surface design pass. Its final Task 10
package and records are in the [Test Explorer release record](docs/release/2026-12-21-test-explorer.md)
and [live check](docs/research/2026-12-21-test-explorer-live-check.md). Final
scoped reviews A and C accepted `d5169ba`; final review B accepted `4e54f35`;
final review D accepted the final package (`9b67661`), code (`4e54f35`) and docs
(`3909413`), with residual non-blocking evidence-record corrections folded into
the final 2B sign-off docs commit. **Final 2B sign-off is recorded; phase 2B is
closed, and this is the phase 3 closure baseline.** The final 2B package remains
`target/post-0.1-bundle/2026-12-23-9b67661/` (release-tree commit `9b67661` on
`4e54f35`); its package README was frozen before D acceptance and its
not-final/pending-D text is superseded by the sign-off records. The blocking
selected/rerun-scope issue found on the previous `b7dc3e5` package was fixed by
`4e54f35` and live-verified (Run Selected 1 passed/1 test; Rerun Failed 1
failed/1 test); see the release record. The previous `2026-12-23-b7dc3e5/`
package, docs `15acbeb`, candidate `2026-12-23-8a9e98f/` and `52f4ac8` SBOM
history are not the final package. The current phase-2A package (kept as rollback) is at
`target/post-0.1-bundle/2026-12-22-e8991aa/` and is recorded in the
[terminal workspace build notes](docs/release/2026-12-21-terminal-workspace.md);
the [one-click launcher build notes](docs/release/2026-12-21-one-click-launcher.md)
and the [Story-source-fallback build notes](docs/release/2026-12-20-elucid-story-fallback-build.md)
remain the records for the earlier `883b5a6` and `89b347d` packages.

- **Project selection.** **Choose project** opens the native OS folder chooser;
  the selected path is shown before **Start** opens the project. Manual path
  entry, the typed-path command action and unsaved-buffer checks remain. The
  folder chooser uses the Tauri dialog plugin and its `dialog:allow-open`
  capability.
- **Editor.** The Explorer shows indexed editable files and policy-visible
  folders, including empty folders. Files and folders can be created, renamed
  and deleted (folder deletion requires confirmation); moves are available by
  entering a new path in the rename fields. Tabs keep unsaved buffers, guard
  closes and project switches, refresh after external/agent writes and warn on
  disk changes. In-editor find uses CodeMirror search (Ctrl/Cmd+F) and has a
  UI test. Editable files remain bounded, path-checked and hash-guarded.
- **Quick Open.** `Mod+P` (or **Quick Open files** in the command palette)
  opens a fuzzy path picker over the indexed editable files. It handles
  loading, errors, empty projects and no-match states, excludes policy-excluded
  files, moves with the arrow keys, opens the file in the Editor and focuses
  CodeMirror. The status bar shows the shortcut. Go-to-line and go-to-symbol
  remain future work. See the
  [Quick Open implementation and live check](docs/research/2026-12-20-quick-open.md).
- **File safety.** Saves now stage into a same-directory scratch file, fsync
  and atomically replace the target; the scan ignores those scratch files.
  Mode, owner and group are preserved, a writable parent folder is required,
  and writes to multiply hard-linked files are refused. File and folder
  renames use a platform no-replace operation, so a concurrent destination
  cannot be overwritten.
- **Terminal.** A real interactive PTY workspace (portable-pty + xterm.js)
  opens from the editor as a resizable bottom panel (`role=separator` with
  pointer drag, `ArrowUp/Down/Home/End` keyboard resize, double-click
  maximize, `Maximize`/`Restore`/`Close`) hosting **multiple tabs** — each
  with a live status dot, `×` close, `···` menu, `+` new-terminal button
  and roving focus (`ArrowLeft/Right/Home/End`, `Enter`/`Space`). Input and
  resize are queued during startup. Views
  stay mounted across panel close/reopen: shells, PTYs and scrollback
  survive; only the DOM is hidden. New tabs inherit the active tab's OSC 7
  cwd; lazy-loaded search (`@xterm/addon-search`) and safe URL links
  (`@xterm/addon-web-links`, scheme-filtered) are available; safe shell
  integration adds OSC 7/OSC 133 markers for bash/zsh/fish while
  preserving the user's own `PROMPT_COMMAND` hooks. A separate waiter
  removes naturally exited shells from the manager and terminates the
  shell session's processes, including background jobs that keep the PTY
  open; the project-switch guard confirms before terminating open
  terminals, and closing a tab cleans its session.
- **Agent.** The native Engine agent provides durable sessions, Ask/Plan/Build
  modes, per-write/command approvals, diffs, cancellation, remote consent,
  search/read tools and shell commands. Build writes are checkpointed per
  record and can be restored individually or across the whole session. The
  session-wide restore preflights every path, blocks on a conflict without
  changing files, is idempotent, and records each applied path. Shell command
  side effects are explicitly not reversed.
- **Run ports.** Preferred and fallback ports are reserved with a loopback
  probe listener plus a per-user advisory file lock, and a node retries on a
  fresh allocation if an external process wins the port after release. The
  preview target follows a reallocated port.
- **Workspace focus and onboarding.** Local Control, Observed Story and Source &
  Editing can collapse to labelled strips while the remaining region takes the
  width; the last open region cannot be collapsed. Zen mode hides all chrome and
  the side regions, Preview expands into a large in-app dialog, and an empty
  workspace is replaced by one designed project-onboarding card. Story actions
  clear stale structure targets, open Code and fall back to action-level
  `sourceRefs` when a step has no location.
- **Story source fallback.** Browser stories without runtime frames now get
  inferred sources at read time: Next.js App/Pages routes map navigation URLs to
  page components, and unique literal click labels map to the component chunk in
  the search index. The recorder labels the nearest interactive control and
  ignores `aria-hidden` decoration. Existing stored actions are repaired;
  runtime source maps and adapter mappings still win; ambiguous or generic
  labels stay unknown. See the [source-fallback record](docs/research/2026-12-20-story-source-fallback.md).
- **Visible brand.** The top bar, window title, HTML title, onboarding, dialogs,
  product docs and all four Linux desktop-entry display names use Elucid.
  Package and binary names, app identifier, `.engine/` data, desktop-entry
  filenames, AppImage file name and historical records retain Engine. See the
  naming note above and the [latest build notes](docs/release/2026-12-20-elucid-story-fallback-build.md).
- **Agent web access.** Off by default. When enabled, Engine runs the
  user-selected local Obscura binary as a turn-local MCP stdio child with a
  temporary profile, private-network/file blocking, no stealth identity or
  proxy, and only four allowlisted web tools. Reading and searching run
  automatically once enabled; clicks, fills, selects, checks and key presses
  always require per-call approval showing the page and target. Search uses
  Obscura's Keenable provider and leaves the machine only after its own opt-in.
  Obscura is not bundled; Keenable terms, OS sandboxing and future bundling are
  documented external decisions.

- **Agent voice.** Off until endpoints are configured. Native cpal capture is
  converted in memory to a bounded 16 kHz mono WAV and sent to a user-chosen
  OpenAI-compatible STT endpoint; final assistant replies can be read aloud
  through a separate TTS endpoint. The transcript is an editable review and is
  appended to the composer only by an explicit **Insert**; nothing is sent
  automatically. Remote STT/TTS requires per-use consent enforced in Rust,
  loopback endpoints bypass proxies and redirects are not followed. The
  settings dialog exposes input backend/device selection (PulseAudio and ALSA;
  PipeWire desktops use the PulseAudio compatibility server), language-hint
  dialect and local/remote warnings. No model is bundled and raw audio is never written
  to disk. Optional bearer keys come from `ENGINE_SPEECH_API_KEY` and
  `ENGINE_TTS_API_KEY`; the webview cannot read them. The live check used a
  virtual PulseAudio-backed microphone and scripted speech endpoints, not a
  physical microphone or real model. See the
  [agent voice record](docs/research/2026-12-20-agent-voice.md) and
  [voice research](docs/research/2026-12-20-voice-research.md).

- **API workspace.** A new **API** tab (and top-bar API button) expands across
  Story and Code and provides a native Postman-like client: collections and
  requests, one variable set, keychain-backed secret variables, request/response
  editing, per-origin destination approvals, redacted metadata-only history,
  trusted-origin revocation, OpenAPI 3.0/3.1 YAML/JSON import and read-only
  OpenAPI 3.x/Swagger 2.0 docs. The native runner pins DNS, disables proxies and
  redirects, rejects URL credentials, credentials in sensitive header literals
  and external `$ref`s, and applies per-origin address-class approval. RapiDoc
  15.2.1 is lazy-loaded with Try-it, authentication, mock server and MCP
  disabled. The workspace file is `.engine/api/workspace.json`; this is Engine
  JSON, not OpenCollection YAML, and there is one variable set rather than
  named environments. The OS keychain path was fixed to enable the platform
  native backends; this also fixes the existing AI-key persistence path. See the
  [API workspace implementation and live check](docs/research/2026-12-20-api-workspace.md)
  and the [API/OpenAPI research](docs/research/2026-12-20-api-openapi-research.md).

The agent-integration decisions are final for this branch: the provider-neutral
text tool protocol remains (native provider tool calling is not claimed), no
A0 Lite ACP runtime is bundled, no general MCP host or REA integration is
included, and Bob is not integrated. The one documented MCP exception is the
allowlisted Obscura subprocess used only for agent web access. The reasoning
and future acceptance criteria are in the
[agent integration decision record](docs/research/2026-12-20-agent-integration-decisions.md),
its [web amendment](docs/research/2026-12-20-agent-web-obscura.md) and the
[Obscura/Bob REA analysis](docs/research/2026-12-20-obscura-bob-rea.md).
Real-model quality and native-tool reliability were not evaluated because this
environment has no real model credentials; see the same record. The explorer
has no drag-and-drop; files and folders can be moved by entering another parent
in the rename field. The standalone Tauri command-harness gap and real-model
evaluation remain documented test limits, not hidden claims.

The current research and review records are the
[agent-harness research](docs/research/2026-12-20-agent-harness-research.md),
the [Agent Zero Lite and REA memo](docs/research/2026-12-20-agent-zero-lite-and-rea.md),
the [Obscura and Bob REA analysis](docs/research/2026-12-20-obscura-bob-rea.md),
the [Obscura web implementation record](docs/research/2026-12-20-agent-web-obscura.md),
the [harness/editor gap research](docs/research/2026-12-20-harness-editor-research.md),
the [voice capture/STT/TTS research](docs/research/2026-12-20-voice-research.md),
the [agent voice implementation and live check](docs/research/2026-12-20-agent-voice.md),
the [API-client/OpenAPI research](docs/research/2026-12-20-api-openapi-research.md),
the [API workspace implementation and live check](docs/research/2026-12-20-api-workspace.md)
and the [Quick Open implementation and live check](docs/research/2026-12-20-quick-open.md),
the [post-0.1 code review](docs/research/2026-12-20-post-0.1-code-review.md) and
the [post-0.1 range review](docs/research/2026-12-20-post-0.1-range-review.md).
The [motion research](docs/research/2026-12-20-motion-inspiration.md) records
the animation-list sources and CSS-native motion decisions. The synchronized
design and prioritized work are in the
[post-0.1 editor/agent design](docs/superpowers/specs/2026-12-20-editor-agent-workspace-design.md)
and [workspace plan](docs/superpowers/plans/2026-12-20-editor-agent-workspace.md).
Live checks are recorded for the
[editor and PTY terminal](docs/research/2026-12-20-editor-terminal-manual-check.md),
[agent](docs/research/2026-12-20-agent-live-check.md),
[editor files and checkpoint restore](docs/research/2026-12-20-editor-files-and-checkpoint-live-check.md),
the final [editor/agent follow-up live check](docs/research/2026-12-20-editor-agent-final-live-check.md),
the [workspace focus check](docs/research/2026-12-20-workspace-focus-live-check.md),
the [Obscura web check](docs/research/2026-12-20-agent-web-obscura.md),
the [agent voice live check](docs/research/2026-12-20-agent-voice.md)
and the [Story source fallback check](docs/research/2026-12-20-story-source-fallback.md),
the [one-click launcher live check](docs/research/2026-12-21-one-click-launcher-live-check.md)
and the [terminal workspace live check](docs/research/2026-12-22-terminal-workspace-live-check.md),
plus the final [Test Explorer live check](docs/research/2026-12-21-test-explorer-live-check.md).
The [Elucid workspace program](docs/superpowers/specs/2026-12-21-elucid-workspace-program-design.md)
sequences the post-0.1 work into phases; the
[one-click launcher design](docs/superpowers/specs/2026-12-21-one-click-launcher-design.md)
and [terminal workspace design](docs/superpowers/specs/2026-12-21-terminal-workspace-design.md)
cover the delivered phases 1 and 2A; the phase 2B final Task 10 package is recorded in the [Test Explorer release record](docs/release/2026-12-21-test-explorer.md).

## Workspace layout

```text
apps/desktop/src-tauri   Tauri 2 shell, permissions, IPC commands and shutdown handling
agents/browser           Out-of-tree browser recorder injected by the preview proxy
crates/
  code                   File accounting, decoding, UCM assembly and name resolution
  domain                 IDs, Actions, Steps, Stories and source references
  engine                 Engine facade, session and index lifecycle and evidence pipeline
  evidence               OTLP normalization, source maps, action assembly and stories
  http                   Native API request parsing, policy, DNS-pinned execution and approval boundary
  gateway                Loopback ingest/receiver gateway and preview proxy
  languages              Provider contract, bundled grammar/text pack, optional LSP module and detection
  launch                 Process supervision and crash-safe session records
  lsp-test-server        Controlled LSP peer for tests and acceptance; never shipped
  search                 UCM chunking, code tokenization, BM25/hybrid/literal/regex retrieval and EmbeddingGemma 2 runtime
  speech                 Native cpal capture, in-memory WAV conversion and OpenAI-compatible STT/TTS clients
  store                  SQLite persistence and project-index snapshots
  ucm                    Universal Code Model graph, merge rules and navigation queries
fixtures/web-sql         Owned reference project: React UI, Node server and SQLite
fixtures/web-generic     Generic browser recorder fixture: input, SPA navigation, WebSocket, XHR, console/unload
fixtures/polyglot-code   Grammar-only TS/Java/Python/YAML/HCL/Markdown acceptance project
fixtures/search-eval     Owned cart/order retrieval-evaluation project and fixed case set
ui                       React/TypeScript index, structure and code-navigation UI
docs                     Design spec, plans and research
.github/workflows        Linux/macOS CI
```

The [UI README](ui/README.md) documents the frontend stack and commands. The [fixture README](fixtures/web-sql/README.md) documents the fixture's server, recorder checks and source-map layout. The [generic browser fixture README](fixtures/web-generic/README.md) documents the input/navigation/WebSocket/XHR/console fixture, its source maps and the recorder scenario driver. The [launch README](crates/launch/README.md) documents run-plan detection, supervision, ownership, recovery and the terminal runner. The [languages README](crates/languages/README.md) documents the bundled provider pack and the optional LSP module. The [search README](crates/search/README.md) documents chunking, retrieval, the model artifact, evaluation and boundaries; the [retrieval-evaluation README](fixtures/search-eval/README.md) documents the owned case set.

## Code understanding and indexing (M1A + M1B)

The M1A foundation and M1B index lifecycle are implemented, reviewed and tested. M1A provides:

- full project accounting with explicit `parsed`, `indexed-text`, `catalogued`, `excluded` and `error` states, reasons, hashing, decoding, symlink-safe descriptor-relative reads and an include-excluded policy; directory-walk failures are reported as `ProjectFiles.errors`, non-UTF-8 names become synthetic error records, and the Engine data root is passed as an excluded root so it is never listed or served as source;
- 16 bundled tree-sitter language IDs plus a text provider that keeps file facts for decodable files; malformed grammar input is reported as an error state while text facts are retained;
- deterministic UCM assembly with provider/file-hash provenance, symbol-kind-filtered name resolution, import module placeholders and visibly `ucm.unresolved` targets; same-provider call/reference occurrences are grouped into one edge whose `source.sites` attribute preserves every occurrence;
- deterministic navigation queries: outline, definition lookup, references, callers/callees, dependencies/dependents, impact, architecture, neighborhood (including the containing file's imports for symbol targets) and symbol search; and
- the committed [polyglot acceptance fixture](fixtures/polyglot-code/README.md) and a library-only scan test covering TypeScript, Java, Python, YAML, HCL, Markdown and unknown text.

### Background index, watcher and navigation UI (M1B)

- Opening a project returns immediately with the persisted or empty snapshot; indexing runs in the background with progress, cancellation and stage reporting.
- Committed snapshots (project settings, file inventory, provider metadata, UCM nodes and edges, and diagnostics) are persisted transactionally in SQLite together with row-count metadata. Loading uses one read transaction and validates counts and node/file references; pending migrations take an online SQLite backup first. Reopening loads the last committed snapshot before refreshing it.
- Index jobs are guarded by a project epoch, per-job token and commit lock, so a stale or cancelled job cannot overwrite a newer decision. Opening a project, Rebuild, Delete, include-excluded and Cancel take the same commit guard.
- Sessions read a live snapshot handle. Evidence and browser source maps resolve against the latest committed snapshot, so a session started before the first commit resolves later evidence once the index is ready.
- A recursive `notify` watcher debounces bursts at 250 ms, ignores access events, `.git` and Engine data roots, coalesces events while a job is running into one pending refresh, and starts watcher-triggered jobs from the shared extraction cache.
- The Index trigger and dialog show status, file-state and reason counts, provider facts and coverage, scan diagnostics and every accounted file, with rebuild, cancel, delete and include-excluded controls. The Code/Structure tabs provide architecture, file, outline and symbol-context navigation with provider/confidence labels and open-source actions.

### Optional LSP provider (M1C)

M1C adds an optional semantic provider on top of the grammar/text baseline. The implementation is reviewed and tested; its whole-branch review is complete with all Important findings fixed.

- **Explicit opt-in.** Servers are user-installed tools. Engine never downloads, installs, bundles or auto-starts them. Each catalog entry is disabled by default; the user enables it and may override the command in the Index dialog's Language servers section. Settings are global SQLite rows (migration 0004).
- **Known catalog.** TypeScript/JavaScript (`typescript`, `tsx`, `javascript`) with `typescript-language-server --stdio`; Python with `pyright-langserver --stdio`; Java with `jdtls`; Rust with `rust-analyzer`; Go with `gopls`.
- **Safe commands.** Commands are parsed as argv without a shell, resolved from the user's PATH or an absolute path, and rejected if the path or its resolved target lies inside the project root. The child environment additionally removes empty, relative and project-local PATH entries, so `/usr/bin/env`-style launcher shebangs cannot resolve a project-supplied interpreter. Project-supplied commands are never executed.
- **Read-only and scoped.** The client allowlist contains lifecycle, document sync, document/workspace symbols, definition, references, typeDefinition, hover and call hierarchy. It sends no rename, edit, formatting, code-action or execute-command requests and refuses every other server-to-client request except progress/capability registration and workspace-folder queries. Sessions start lazily per project in their own process group with a canonical root/cwd and bounded timeouts, header/message sizes and query counts; shutdown and failure paths kill the group and do not wait unboundedly for reader threads.
- **Lifecycle and fallback.** Opening, rebuilding, disabling, deleting, switching projects or changing settings replaces or stops the manager; hard starts/crashes are not retried, a request timeout is retried on the next collection, and a missing command is rechecked. Missing, crashing, timed-out or disabled servers leave grammar/text facts, indexing and navigation usable with a visible state and reason. Server facts carry `lsp`/`resolved` provenance and provider id/version/file hash; matched grammar facts remain in `ucm.conflicts`.
- **Surface.** The Index dialog lists every catalog entry with status, executable, effective command, reason and enable/command-override controls. The catalog is fixed in this milestone; there is no general server registry, install flow, semantic-token or diagnostic stream, editing, rename, formatting or execute-command capability.
- **Test peer.** `crates/lsp-test-server` is a publish-false controlled peer used by language, engine and provider-contract tests. It speaks Content-Length JSON-RPC and has full, crash, hang, no-references, outside-definition and capability-isolation modes. It is not part of the app.

### Code search and embeddings (M1D)

M1D adds adapter-independent, on-device code search. The implementation is reviewed and tested; the single final whole-branch review's Important findings were fixed.

- **Chunks.** Every committed project snapshot turns UCM symbols, top-level file gaps, SQL, Markdown and unknown-format text into `search_chunks` whose source bodies are capped at 4000 characters with 400-character overlap, carrying stable structural context and the original body; empty files remain searchable via a non-empty path snippet. BM25 and vectors persist in SQLite migration `0005`; deleting a project or replacing an index clears its rows.
- **Retrieval.** Hybrid search fuses FTS5 BM25 and exact cosine vector candidates (weighted RRF, semantic weight 1.0, lexical weight 0.05, grouping by path/symbol). Natural-language questions work in Swedish and English; exact identifiers, quoted strings and regexes have direct top-1 paths. Exact symbol/path/signature boosts remain, while low-information long-query token overlaps are scaled down. BM25 and literal/regex search work with no model, adapter or LSP server.
- **Model.** The selected artifact is the Apache-2.0 quantized text-only EmbeddingGemma 2 ONNX conversion from `onnx-community/embeddinggemma-2-ONNX@daa72c51243991dfcaf9f9137d2c573d8f7790c0` (base `google/embeddinggemma-2@f9972ac22e696a105c482202646979e33e4b5a1e`, which ships no ONNX). Files, byte lengths and SHA-256 hashes are pinned and verified before loading; the runtime truncates 768 to 256 dimensions and normalizes. It is lazy-loaded, uses one ONNX Environment, unloads after 300 seconds idle and runs a coalescing background embedding job. The model is downloaded only after an explicit user action into the data-directory cache, or supplied as a verified local directory; a verified managed cache is adopted after restart without a download; a missing, corrupt, failed or busy model degrades to BM25 with explicit status and warnings. No reranker, AI answer layer, media encoder, fp16 or automatic model update is enabled. The exact-fp32 artifact from the same conversion was evaluated: quantized NDCG@10 0.8981 vs fp32 0.8960 (within the 0.02 selection margin), so quantized remains selected despite fp32's faster warm inference and larger, slower-loading files.
- **Surface.** `search`, `search_status`, `prepare_search_model` and `use_search_model_directory` are exposed over IPC. The keyboard-first overlay opens from the top-bar trigger, `Ctrl/Cmd+K` or `/` outside text fields; it has Hybrid/Literal/Regex modes, autofocus, arrow-key results, Enter-to-open, model setup/local-directory controls, coverage and honest fallback warnings. Results open the Code tab at the path and line.
- **Evaluation.** The owned [search-eval fixture](fixtures/search-eval/README.md) has 27 fixed cases (natural language, multi-hop, exact identifiers, quoted literals, regexes, short keywords and an unknown-format note). Release-build numbers: hybrid NDCG@10 0.8981, BM25-only 0.5057, hybrid p95 78 ms over all hybrid cases, BM25 p95 8 ms, warm query-embedding p95 62.4 ms, cold load 990 ms. Queries are capped at 4096 characters, empty files are searchable, and a verified managed model cache is adopted after restart without a download. The gated test asserts every natural-language primary result in the top 3, exact/literal/regex top 1, short keywords in the top 5, unknown content searchable, hybrid NDCG@10 ≥ 0.80 with no regression against BM25, no stale project results, and warm p95 targets (BM25 ≤ 150 ms, hybrid ≤ 500 ms). The real-model gate requires a verified model directory; the model-less baseline runs in normal CI.
- **Boundaries.** The evaluation is an owned, small synthetic fixture with a fixed case set; results should not be generalized beyond it. Real language-server compatibility is still tested only through the controlled peer. The model download path is exercised by test servers and local directories, not a live network in automated gates. Search is 0.1 text-only semantic search with exact vector scan and a fixed default embedder.

M1D, M2 and M3 are complete and reviewed. M4 received its final OCR review and its remaining exit audit is closed (the accessibility/layout and both-theme audit is in the [accessibility audit](docs/release/accessibility-audit.md)). M5 is complete to the extent available: the current Linux `.deb`, `.rpm`, AppImage and Tauri-generated Arch source/PKGBUILD bundles were rebuilt in Ubuntu 24.04.5 from post-review source through `0fcdcec` with refreshed SBOMs (including the pinned JVM agent/extension resources); the `.deb` was clean-installed with `apt` in the dedicated Ubuntu 24.04.5 rootfs and verified through a keyboard-driven launch, project open, manual start/stop, close with a stopped session and close with a live session, with no Engine window, project listener or database corruption left behind ([clean-install audit](docs/release/clean-install-audit.md)); the current AppImage and extracted RPM application binary also launched and their packaged resources matched the repository. Earlier host-built packages were launched and keyboard-driven on Hyprland 0.57.2 Wayland, and the main shell/palette/Data/Design/Keyboard shortcuts/Search were reviewed in dark/light/contrast. Packages carry third-party notices, a validated CycloneDX SBOM and the OTel agent license report under `notices/`; `cargo-deny` and both npm audits pass. AUR publication, macOS packaging/signing and the other external distribution items remain. The final whole-0.1 OCR review ran once with 24 high, 185 medium and 190 low findings; all highs are addressed or dispositioned, all 20 security findings are addressed (18 fixed, 2 accepted; see the M5 plan), and further post-review medium bug fixes were made in `a1cc621`/`4b442c4`/`d73163a`/`02c19d2`/`8b2271a`/`9c34e0d`/`21d4f1f`/`1044c7d`/`1abefff`/`614a1db`/`0fcdcec`; all bug-level medium findings are now fixed or dispositioned (the remaining 15 are recorded in the [final-review bug dispositions](docs/release/final-review-bug-dispositions.md)), while the 59 non-bug medium and 190 low findings and the review's coverage limits (report: 6 of 165 selected items failed; `review_limit_reached` warnings) are accepted as known non-blocking 0.1 limitations; the review was partial and was not re-run. Earlier host-built package checks also completed manual and detected-plan session lifecycles, an Engine SIGKILL/relaunch drill that cleaned the orphaned server, and a project-process restart from the command palette. The Code view now uses Shiki 4.6.1 syntax highlighting for detected languages with a plain-text fallback, and Search/Structure navigations carry indexed file hashes so the Code pane can show source drift. The browser recorder bounds target labels, attributes field inputs to the right action, records submit-like clicks without a form submit, captures Request-object bodies and typeless responses, leaves streaming response bodies uncaptured, and attributes an XHR opened in one Action and sent in another to the sending Action.

### Run system and preview (M2)

- **Run plans.** Detection reads package scripts, README commands, Kiri Compose files, Makefiles and Dockerfiles and records evidence. Detected candidates and manual commands are saved as plans; a saved plan must be explicitly confirmed, edits clear confirmation, and changed detection is reported as a concrete executable/evidence diff that blocks Start until explicit reconfirmation. Saved edits are never overwritten. Node and preparation commands, working directories, environment, ports, dependency edges, readiness checks and preview targets are editable; detection warnings are shown. The Engine validates the plan and its DAG before starting.
- **Supervision.** One active session runs plan nodes in their own process groups, allocates preferred or ephemeral ports, waits for TCP/HTTP/log/process readiness with a bounded startup prep, keeps bounded node and preparation logs, stops dependents before their dependencies, isolates crashes and restarts dependents, supports single-node restart, and records ownership so pre-existing Compose services are never stopped. Kiri Compose uses its configured host ports (never a silently remapped alternative), queries the complete service inventory, owns services without published ports, and preserves ownership across node restart. Session records persist across restart; stale owned processes are cleaned only after verifying the session env marker, pid/pgid and start time. A live unverified record is retained, not deleted. **Kiri is Engine's container engine; Docker is not selected or run.**
- **Preview.** The loopback proxy forwards every HTTP method and WebSockets, strips ingest and recorder tokens, rewrites Origin/Referer/Location, accepts only the exact loopback preview host and origin, and serves the sandboxed iframe. HTML preview responses receive the browser recorder; injection is reported as pending, injected, degraded, unavailable or failed. Trace context travels only in an origin-bound preview URL prefix that the proxy removes before forwarding; the proxy adds `traceparent` only to the same-origin upstream request. Same-origin redirects keep the prefix, while cross-origin fetch/XHR redirects never receive `traceparent` (browser-supplied traceparent headers are stripped). External browser fallback remains. The Tauri CSP allows only the loopback preview surface and IPC, with no remote-domain IPC access.
- **Capabilities.** `capabilities` reports reading/index coverage, search and model state, language servers, launch state (`detected`/`manual`/`unavailable`), preview, recorder injection, OTLP, correlation, runtime adapters and AI, always derived from real state with reasons. M2 ships no runtime adapter and no AI provider; they are reported as unavailable and not configured.
- **Terminal.** A command typed in the terminal runs with the active session environment in the project root. Program and arguments are passed separately (no shell interpolation; quoted/escaped argument editing is supported), and the run is stored as a `Command` Action with a root `Process` step, exit code, error and bounded output. Commands have a 600 s bound, the terminal result exposes the failure reason, and **Stop remains available while a command is running**, terminating it through the Engine session cleanup. Session node and preparation logs are available through a bounded polling viewer; no environment values are rendered.
- **UI.** The run-plan screen shows detected evidence and warnings, saved plans, the changed-detection diff, the explicit confirmation gate and an editor. The session panel shows node state, ports, readiness, errors, bounded live node logs, successful preparation logs, restart and stop. A Preview/Terminal tab switches the embedded app pane, with Stop available during a terminal command; capabilities are in the top bar; a startup/data-directory failure (for example another Engine instance holding the data-directory lock) is shown as a dedicated error surface instead of the workspace.

Current code-understanding and indexing boundaries are recorded so they do not become silent omissions:

- Grammar lowering uses one shared AST traversal with per-language rules; tree-sitter query packs, deeper Rust/Go containment and richer SQL/CSS/HTML structure remain follow-up provider work (see the [languages README](crates/languages/README.md)).
- Call/reference resolution is a deterministic name heuristic filtered by symbol kind; ambiguous or missing targets stay unresolved and are never upgraded by grammar. Optional LSP facts supplement this when a server is enabled and healthy.
- The decoder is intentionally permissive (replacement for invalid bytes), so the `DecodeError` state is reserved rather than emitted; per-file read and provider failures (including provider panics) are reported. VCS ignore handling uses repository/ancestor rules and built-in vendor defaults; user-global gitignore is not consulted.
- Architecture is a top-level path-segment/language summary, not a semantic package graph. UCM semantic nodes cover parsed/indexed text; excluded, catalogued and unreadable files remain inventory records (plus any `ProjectFiles.errors` diagnostics). Provider capabilities and versions are at provider/pack granularity rather than per language or per grammar crate.
- The provider-extraction cache is in memory only. It is owned by the active Engine, reused for watcher and pending refreshes, and discarded on Engine restart and on explicit open, rebuild and include-excluded jobs. There is no on-disk provider-extraction cache.
- Delete clears the persisted index and stops the watcher. Automatic refresh remains stopped until an explicit rebuild or reopening the project. Watcher startup failures are reported in Index status but do not block manual rebuild.
- M1B persists one active project snapshot at a time; there is no cross-project navigation, index history, versioning or export.
- Evidence that arrives before the first successful index commit is not retroactively relinked; later evidence uses the latest committed snapshot. The manual walkthrough waits for Index ready before starting a session.
- The Code tab is a read-only, line-numbered source viewer with target-line highlighting and Shiki 4.6.1 syntax highlighting for the languages Engine detects (TypeScript/TSX, JavaScript/JSX, Python, Java, YAML, HCL, JSON, TOML, Markdown, HTML, CSS, Bash, SQL, Rust and Go), lazily loaded with a plain-text fallback. The M1D search overlay opens results directly in the Code tab. Optional LSP and M1D chunks/embeddings are implemented, and the M2 embedded loopback preview and run system are complete.

## Prerequisites

- Rust with `rustup`. The repository pins **Rust 1.100.1** in `rust-toolchain.toml` and needs `rustfmt` and `clippy`.
- **Node.js 24 or newer** and npm. CI runs Node 24.
- **Playwright Chromium** for the fixture browser tests: `(cd fixtures/web-sql && npx playwright install chromium)`.
- A graphical session for the Tauri window. The automated Rust and UI tests do not need a display.
- Optional language servers are user-installed tools; no real server is required for the baseline or tests. The controlled test peer is built from this repository.
- **Optional Kiri** is the Docker-compatible container engine used for Compose projects. Engine never installs, bundles or selects Docker; a Compose plan is proposed only when a `kiri` CLI is on `PATH`, and the Kiri daemon must be running for actual Compose execution. The automated tests use a controlled fake `kiri` and need neither Kiri nor a daemon.

Linux also needs the Tauri 2 webview and build prerequisites. On Debian/Ubuntu:

```sh
sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
  librsvg2-dev libxdo-dev libssl-dev pkg-config patchelf
```

On Arch/CachyOS, install `webkit2gtk-4.1`, `gtk3`, `librsvg`, `pkgconf`, `patchelf` and the base development toolchain (`base-devel`). The app has no tray yet, so no AppIndicator package is required. Check the webview with:

```sh
pkg-config --modversion webkit2gtk-4.1
```

macOS uses the system WebKit and needs the Xcode command-line tools. macOS signing and notarization remain external release dependencies.

## Install and build

Run these from the repository root:

```sh
npm ci --prefix ui
npm ci --prefix fixtures/web-sql
npm --prefix fixtures/web-sql run build
npm ci --prefix fixtures/web-generic
npm --prefix fixtures/web-generic run build
(cd fixtures/web-sql && npx playwright install chromium)
npm --prefix ui run build
```

The last command matters before any Cargo command that builds `engine-desktop`: the Tauri crate embeds `ui/dist` at compile time. If you edit the UI, rebuild it before rebuilding the desktop crate.

The fixture build produces `fixtures/web-sql/dist`, including the source maps used to map the browser's `fetch` call to `web/src/App.tsx`. Both `node_modules` and `dist` are ignored.

## Tests and checks

After the install/build steps:

```sh
cargo build -p engine-lsp-test-server
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check -p engine-desktop

npm --prefix ui test -- --run
npm --prefix ui run lint
npm --prefix fixtures/web-sql run test:e2e
```

Dependency policy: with cargo-deny 0.22.3 installed, run `cargo deny check` (advisories, bans, licences and sources) and audit the pinned npm graph with `npm --prefix ui audit --omit=dev` and `npm --prefix ui audit`. The CI `dependency-policy` job runs the same checks. CycloneDX SBOMs and the licence report are under [docs/release/sbom](docs/release/sbom/README.md) and [docs/release/licenses](docs/release/licenses/opentelemetry-javaagent-2.34.0-licenses.md), and release packages carry them under `notices/`.

`cargo test --workspace` includes the Rust unit tests, the desktop command tests, the grammar-only polyglot acceptance test, the M1B index lifecycle acceptance test (`crates/engine/tests/index_lifecycle.rs`) and the fixture end-to-end test that drives a real browser click through the browser recorder, preview proxy, OTLP ingest, assembler and store. The lifecycle test copies the polyglot fixture, adds malformed, catalogued and excluded files, and verifies background indexing, watched refresh, delete, rebuild and reopen persistence. The end-to-end test requires the fixture to be built and Playwright Chromium to be installed; the polyglot scan and index-lifecycle acceptance tests need neither a browser nor a running project. The separate fixture e2e command runs the fixture's standalone browser test. The M1B final review added regression tests for commit serialization, snapshot integrity and migration backups, live session snapshot resolution, watcher pending/error recovery, JSON DTO field contracts and UI focus/accessibility. The M1C suite builds the controlled peer first and adds `crates/languages/tests/provider_contract.rs` and `crates/engine/tests/lsp_lifecycle.rs`: provenance/conflict merging, read-only method checks, enable/disable/delete/rebuild, missing and crashing fallback with grammar and text navigation, settings persistence, project-switch shutdown and watcher reuse. The peer is test-only. M1C's final whole-branch review is complete and all Important findings were fixed.

The M1D suite adds search tokenizer/chunk/retrieval/model/asset tests, store migration/FTS/vector tests, Engine lexical/hybrid/model-lifecycle tests, the model-less BM25 retrieval evaluation and the gated real-model quality/performance evaluation. The 27-case fixture, thresholds, model artifacts, ranking measurements and accepted limitations are documented in the [search README](crates/search/README.md). The model-less baseline always runs; the real-model gate is opt-in and requires a verified local directory:

The M4 suite adds provider-neutral AI client tests (5, real loopback HTTP), Engine AI acceptance tests (no provider, no startup call, redaction, streaming/citations/history, remote consent before network), store retention/pinning/orphan-payload tests and Engine retention/diagnostics tests; UI tests cover the AI sheet (preview/consent/streaming/citations/settings), command palette, keymap capture/remapping, status/theme shortcut flows and the data dialog. The M3 suite adds OTLP JSON/protobuf/gRPC/auth, normalization/provenance/raw evidence/UCM drift/values-redaction/payload tests, JVM extension Maven tests (8), JVM adapter contract/unit (7) and gated framework-free e2e, Spring adapter/meta tests (4), React adapter/script validation, the gated Spring+React onboarding and JVM-only removal end-to-end tests, a shared built-in adapter contract/removal suite, and gateway script/config tests. Run the Java/Spring/React gates with JDK 21, Maven, Node 24, the pinned OTel agent and Playwright:

```sh
scripts/prepare-jvm-agent.sh
mvn -q -f agents/jvm/pom.xml package
mvn -q -f agents/jvm/pom.xml test
ENGINE_JVM_JAVA="$JAVA_HOME/bin/java" ENGINE_JVM_MAVEN=mvn cargo test -p engine --test jvm_adapter
ENGINE_JVM_JAVA="$JAVA_HOME/bin/java" ENGINE_JVM_MAVEN=mvn cargo test -p engine --test spring_react_onboarding
```

The Tauri bundle configuration includes the built OpenTelemetry agent and Engine extension as desktop resources, so run the prepare/package steps above before `tauri build` (the packaging CI job does).

Linux release artifacts must be built in the target distro/toolchain environment. The final 0.1 packages were built inside Ubuntu 24.04.5 with its WebKitGTK/GTK development packages, Node.js 24 and Rust 1.100.1. From `apps/desktop`:

```sh
../../ui/node_modules/.bin/tauri build --ci --bundles deb,rpm,appimage,pacman
```

These local bundles are unsigned. The current artifacts target glibc 2.39 or newer; the `.deb` and `.rpm` declare `ca-certificates` and `xdg-utils` as well as the GTK/WebKitGTK stack. Build release packages on a supported distro baseline: a binary built only on a newer rolling host can require a newer glibc than the target provides. Baseline artifact hashes, installation commands and the repeated package-manager clean-install lifecycle are in the [release notes](docs/release/2026-12-19-engine-0.1.md) and [clean-install audit](docs/release/clean-install-audit.md). The artifacts in `target/release/bundle` are the baseline 2026-12-20 package build from post-review source through `0fcdcec`, with refreshed SBOMs.

The final Task 10 phase 2B build is in `target/post-0.1-bundle/2026-12-23-9b67661/` (release-tree commit `9b67661` on code/design `4e54f35`; the previous `b7dc3e5`/`15acbeb`, candidate `8a9e98f` and stale `52f4ac8` SBOM commit are history). It builds the Test Explorer increment, the selected-scope result fix and the accepted design pass on the Elucid-visible phase 2A tree. Final review A and C accepted `d5169ba`; final review B accepted `4e54f35`; final review D accepted the final package (`9b67661`), code (`4e54f35`) and docs (`3909413`) and recorded final 2B sign-off. The final live check verified the fixed F1/F2/F3 and C I-1/C I-2 paths, Run Selected 1 passed/1 test and Rerun Failed 1 failed/1 test; no new blocking live finding was observed. See the [release record](docs/release/2026-12-21-test-explorer.md) and [live check](docs/research/2026-12-21-test-explorer-live-check.md). Phase 2B is closed; phases 3–9 and phase 10 remain pending.

The phase 2A branch build through `e8991aa` (phase 2A close; the earlier `2fbcf8a` bundle at `target/post-0.1-bundle/2026-12-22-2fbcf8a/` predates the review fixes and is kept as history) keeps the 0.1.0 package version and is in `target/post-0.1-bundle/2026-12-22-e8991aa/` (deb, rpm, AppImage, pacman source and locally built Arch package). It adds the phase 2A multi-tab terminal workspace: a resizable bottom panel (pointer drag, `ArrowUp/Down/Home/End`, double-click maximize, `Maximize`/`Restore`/`Close`) in the editor's right column hosts multiple PTY tabs with status dots, `×`/`···`/`+` controls and roving focus; views **stay mounted** across panel close/reopen, new tabs inherit the active tab's OSC 7 cwd, lazy-loaded search and scheme-filtered URL links ship, safe shell integration (bash/zsh/fish, percent-encoded OSC 7, single fish frame) preserves the user's own `PROMPT_COMMAND` hooks, palette commands drive the panel, opening another project confirms before terminating open terminals, and the right-rail pane tab/heading formerly labelled **Terminal** (the session command runner) is renamed **Commands** (the top-bar ⌘ command-palette button is the pre-existing control). The whole-branch review found no Critical issues; its Important findings are fixed in `8a99218`/`e8991aa`: `Close others` in the tab menu with live-shell confirmation, the terminal settings control reachable in the zero-tab state with styled menu, `aria-labelledby` menus, an accessible search-result status live region, search-bar/`searchOpen` lifecycle cleanup, `is-hidden` editor-work area under a maximized panel, and `×`/`···` action strips re-synced on tablist scroll (2A default `Terminal N` titles remain supported; phase 5 adds manual > OSC > cwd/shell basename precedence). The clean-installed final `.deb` live-checked on a copy of the user's project with isolated data: Start → `SESSION LIVE` (`READY dev (npm) pid 229 http:3000`) → zero-tab empty state with the settings gear → styled "Automatic shell integration" menu → three tabs (`.bashrc` hook sentinel `hook-run live-check-2a <pid>` per shell) → maximize covering the editor-work area → Restore; the earlier `2fbcf8a` run had already verified open/close/reopen retention, OSC 7 cwd inheritance, `echo LIVE-MARK-1 && pwd`, separator resize, `cd /tmp` + tab 3 `pwd` `/tmp`, zen and Stop independence. See the [live-check record](docs/research/2026-12-22-terminal-workspace-live-check.md) for screenshots and limits (the `···` Close others dropdown, horizontal tablist scrolling and search-bar typing were not drivable under synthetic events and rest on the 426-test UI suite). All four desktop entries display Elucid while the package and binary names, app identifier, `.engine/` data, desktop-entry filenames and AppImage file name remain Engine. The Arch package was built and inspected, not clean-installed. The `apt-get` install exited 100 only because the rootfs's unrelated `openssh-client` postinst hit `chgrp: Invalid argument` under single-UID `bwrap`; dpkg reports `engine` as `install ok installed` with no missing libraries. The `.deb` did not repeat the earlier focus/API/QuickOpen/OpenAPI UI sequence; the `3f8407e` clean install remains that evidence. The Rust graph has 700 components, the production UI graph 312 (including RapiDoc and the two MIT `@xterm` add-ons), the JVM extension 19, the OTel agent 64 and the aggregate 1,099 (SBOM/notices byte-identical to the `2918e45` refresh). See the [phase 2A build notes](docs/release/2026-12-21-terminal-workspace.md), the [one-click launcher build notes](docs/release/2026-12-21-one-click-launcher.md) and the earlier [`89b347d` build notes](docs/release/2026-12-20-elucid-story-fallback-build.md).

The previous branch build through `883b5a6` keeps the 0.1.0 package version and is in `target/post-0.1-bundle/2026-12-21-883b5a6/` (deb, rpm, AppImage, pacman source and locally built Arch package). It adds the phase 1 one-click launcher: opening a project shows a detected-plan card (`npm run dev`, port, `Customize launch`) with **Start**, and Start confirms the plan and launches it in one action — no Program/Port/Arguments fields and no Run plan panel before or after a start. Session and Preview panels appear only after a start. The clean-installed `.deb` live-checked the whole flow on a copy of the user's project with isolated data: first run → detected `npm run dev` + `Port 3000` card → Customize launch plan detail (evidence lines and **no production build prep** for the dev candidate; `start`/`serve` retain the `Build` prep per the detection code change, with current Rust tests covering dev/start and `serve` following the same production gate) → Start → `SESSION LIVE` with `READY dev (npm) … http:3000`, Next.js `✓ Ready in 155ms`, the Preview pane's `LIVE URL` with `Recorder injected` and Story recording `Load "/"` at `src/app/page.tsx:35` → Stop returns to `NO SESSION`. See the [live-check record](docs/research/2026-12-21-one-click-launcher-live-check.md). All four desktop entries display Elucid while the package and binary names, app identifier, `.engine/` data, desktop-entry filenames and AppImage file name remain Engine. The Arch package was built and inspected, not clean-installed. The `.deb` did not repeat the earlier focus/API/QuickOpen/OpenAPI UI sequence; the `3f8407e` clean install remains that evidence. The Rust graph has 700 components, the production UI graph 310 (including RapiDoc), the JVM extension 19, the OTel agent 64 and the aggregate 1,097 (unchanged — the launcher adds no new dependencies). See the [one-click launcher build notes](docs/release/2026-12-21-one-click-launcher.md) and the earlier [`89b347d` build notes](docs/release/2026-12-20-elucid-story-fallback-build.md).

The previous final branch build through `3f8407e` keeps the 0.1.0 package version and is in `target/post-0.1-bundle/2026-12-20-3f8407e/` (deb, rpm, AppImage, pacman source and locally built Arch package). Its `.deb` passed a clean-install check of the package's focus/API/QuickOpen/OpenAPI paths: workspace pane collapse/zen, packaged API workspace request/approval/response, Mod+P Quick Open and editor focus, and read-only OpenAPI docs rendering; the AppImage and extracted RPM payload reached clean first runs. Voice recording and Obscura web remain covered by their host live checks rather than repeated in this clean install. The generated Arch package was built and inspected. The final Rust graph has 700 components, the production UI graph 310 (including RapiDoc), the JVM extension 19, the OTel agent 64 and the aggregate 1,097. This build supersedes `27b25f2` for these increments. See the [final build notes](docs/release/2026-12-20-engine-0.1-final-build.md).

The previous post-baseline editor/agent build through `27b25f2` keeps the 0.1.0 package version and remains in `target/post-0.1-bundle/2026-12-20-27b25f2/` (deb, rpm, AppImage and pacman source). Its `.deb` passed a clean-install check of the empty first run, the native **Open project** folder picker and **Start**, Explorer folder create/rename/delete, light-theme CodeMirror find, and packaged agent write/approval/session-wide restore; the final AppImage and RPM payload binaries launched with clean first runs, and all final packaged launches closed with exit code 0. It supersedes the `b92d0a8` review-fix build (retained at `target/post-0.1-bundle/2026-12-20-b92d0a8/`, with its [build notes archived](docs/release/2026-12-20-editor-agent-build-b92d0a8.md)) and the `5744cf0` build (retained at `target/post-0.1-bundle/2026-12-20-5744cf0/`). SBOMs and notices were refreshed for CodeMirror, xterm.js, `portable-pty`, `similar`, the native folder dialog and the final dependency graph: Rust 617, production UI 309 and aggregate 1,013 components. See the [27b25f2 build notes](docs/release/2026-12-20-editor-agent-build.md), the [final live-window check](docs/research/2026-12-20-editor-agent-final-live-check.md), the [agent-integration decisions](docs/research/2026-12-20-agent-integration-decisions.md) and the complete [range review](docs/research/2026-12-20-post-0.1-range-review.md).

The `pacman` target emits an Arch source tarball, `PKGBUILD` and `.SRCINFO` for `makepkg`/AUR publication rather than a prebuilt `.pkg.tar.zst`; the final bundle also contains an `engine-bin` package built locally with `makepkg`. The generated PKGBUILD carries `license=unknown` unless the Tauri bundle license is set and still needs a public source URL before AUR publication; Elucid itself is MIT-licensed (see LICENSE). The final `.deb` declares `libasound2t64` and `libdbus-1-3` in addition to the GTK/WebKitGTK and XDG dependencies; the Arch package declares `alsa-lib` and `dbus`. The macOS `.app`/`.dmg` bundles are built by the macOS CI job. Release packages also carry `third-party-notices.md`, a validated CycloneDX SBOM and the OpenTelemetry agent licence report under `notices/`.

The M2 suite adds run-plan detection/validation/persistence, process supervision, crash/restart/stop and session-recovery tests, Kiri Compose inventory/restart/fixed-port tests, preview proxy method/WebSocket/security/injection/trace-boundary tests, recorder evidence tests, a generic browser end-to-end test (including same-origin→cross-origin fetch/XHR redirect trace checks), a web-sql detected-plan end-to-end test with a supervisor-allocated port, capability-state tests and terminal command/evidence tests (including Stop cleanup and failure reasons). Its desktop command tests cover capability, run-plan, session-log and terminal IPC; the UI tests cover the plan editor/confirmation gate, changed-detection diff, session logs/prep logs/restart/stop, capability badge, terminal pane/Stop and App integration. The generic browser fixture must be installed and built as shown above; the Rust `generic_browser_e2e` test starts it through its detected run plan and drives its recorder scenario.

```sh
ENGINE_EMBEDDING_MODEL_DIR=/path/to/embeddinggemma-2 \
  cargo test --release -p engine --test search_eval --test search_eval_embedding -- --nocapture
```

Run the desktop UI with the native window:

```sh
npm --prefix ui run build
cargo run -p engine-desktop
```

The Tauri app stores its Engine data under the platform application data directory, for example `~/.local/share/dev.engine.desktop` on Linux or `~/Library/Application Support/dev.engine.desktop` on macOS.

### Evidence and runtime adapters (M3)

- **Ingest and evidence.** The loopback gateway accepts authenticated OTLP/HTTP JSON and protobuf (`/v1/traces`), OTLP/gRPC `TraceService/Export`, and the agent hello handshake; it normalizes spans into typed Steps with link/root provenance, direct/mapped/inferred/unknown source resolution, bounded raw evidence, UCM links and an inferred-link uniqueness rule. Browser, OTLP inbound/background and terminal evidence share one Story builder.
- **Values and privacy.** Values are off by default and per session; the recorder polls the session mode and only then captures fetch/XHR text bodies and bounded binary metadata. The Engine redacts deterministically at the capture boundary (Authorization/Cookie/Set-Cookie, token/password/secret keys, Basic/Bearer/JWT/private/cloud keys, SQL literals) before storage, caps payloads at 8 KiB, stores them once by SHA-256, and never records raw secrets in headers, Story evidence, logs or the session record. `ValueRef` label/binary, `read_payload`, the UI toggle and redacted payload previews are implemented.
- **JVM runtime adapter.** `crates/adapters` contains the framework-independent JVM adapter and optional Spring Boot enrichment. The adapter detects Maven/Gradle/Java projects, proposes a confirmed runnable-jar plan (Maven prep, allocated port, readiness) and attaches the pinned OpenTelemetry Java agent 2.34.0 plus the Engine extension 0.1.0. The extension emits application method spans (`engine-jvm`), source/frame attributes, error spans and a token-authenticated hello; JDK/library/agent internals are excluded and all agent failures are swallowed. `scripts/prepare-jvm-agent.sh` pins/downloads the agent for builds/tests; desktop packages bundle that pinned agent and the Engine extension (env-var overrides still win). Spring enrichment adds observed route/controller/service/repository/data-access labels without creating Steps; it resolves class- and method-level annotations from a tree-sitter Java AST, so comments, call sites and unrelated overloads are not mistaken for the observed method. Removing it, or the React adapter, leaves the JVM/OTel and generic recorder paths working.
- **React and onboarding.** The React adapter injects a static browser script after the generic recorder, reports component stack and handler, and marks a unique handler source as inferred (generated bundles are not selected). The onboarding path is proven on `fixtures/web-spring` (Spring Boot 4.2.1, H2/JDBC, external HTTP call, React 19/Vite with source maps): one Story shows React click → browser fetch → controller → service → repository/SQL → external call → response, with direct/inferred provenance. A second gated run removes Spring and React and verifies generic recording plus UCM/search/read.
- **Honesty and overhead.** The capability readout separates runtime adapters, browser adapters and attached agents. The JVM overhead benchmark (`scripts/bench-jvm-overhead.sh`, jvm-plain fixture, 50 requests) measured roughly 1.3 s OTel-agent startup, +48 ms for the extension, and +0.37 ms per request (+13% vs agent-only); the recorded budget is extension startup ≤250 ms and ≤20% per-request overhead, so the default caps stay enabled. These are reference-fixture measurements, not a universal guarantee.
- **Known M3 limitations.** The Java extension instruments application methods and depends on the pinned upstream OTel agent; framework/library semantics beyond observed OTel/Spring annotations remain external. The Spring fixture's external call targets TEST-NET (`192.0.2.1`) so the Step is deliberately an error/blocked call; no real cloud provider is contacted. The React handler source is inferred by unique UCM symbol and remains unknown when ambiguous or minified. Values/redaction covers the documented text and binary-metadata paths, not arbitrary binary payloads.

### AI explanations, keyboard-first polish and data retention (M4)

- **AI providers and keys.** OpenAI-compatible (including local Ollama/LM Studio/llama.cpp/vLLM endpoints), Anthropic Messages and Google Gemini chat profiles; profile CRUD/default, connection test and model listing. Keys are tried in the OS keychain (Secret Service/KWallet on Linux, Keychain on macOS), verified, and otherwise held only in the process session with an explicit session-only label; no key is stored in the database, logs, diagnostics or prompts. No provider is configured by default and no AI request runs at startup.
- **Context, consent and citations.** The Engine builds a deterministic brief from the selected Action/Step/file/selection/search target: observed steps/timings/status/provenance, source excerpts, UCM neighbourhood, and (only when values mode is on and opted in) already-redacted values. The brief is redacted again before display/sending, sized to the profile's token budget with an explicit truncation marker, and never includes keys, session tokens, environment variables, unrelated files or unverified evidence. Any non-loopback destination is marked remote and requires the displayed evidence preview plus an explicit per-send consent before any request. Answers stream with a provider/model label and AI-generated badge; citations are clickable only when they match supplied sources, unmatched citations are flagged, and local history can be deleted or cleared. A plain one-click retry exists; no automatic retry loop spends quota.
- **Engine/Tauri surface.** Migration 0009 adds AI provider/answer tables (no key columns); Engine AI runtime, context builder, streaming/cancel via a Tauri Channel, history, tests for no-provider/no-startup-request/redaction/consent/streaming/citations. The AI UI has a provider settings view, preview/sources, consent, streaming answer, citations, sources-used, retry/cancel, follow-up turns, search-target answers and history.
- **Keyboard-first product.** Command registry/palette, a Standard keymap with Mod chords and a Space leader, Navigate/Insert mode (bare/leader shortcuts pause while typing; modified shortcuts stay global), rebind capture with local persistence and Standard reset, help/shortcut dialog, status bar with mode and current context, and dark/light/high-contrast themes with a persisted cycle. The app-level commands cover start/stop/preview/values/search/AI/theme/project/index/plan/data actions. Since `89e05e8` the palette also exposes every visible Engine screen control, including controls inside open dialogs and search result options; the full populated-App accessibility/layout audit and all-view both-theme sign-off are closed (see the [accessibility audit](docs/release/accessibility-audit.md)).
- **Retention/security.** Default retention is 30 days or 2 GiB of evidence (whichever comes first); actions can be pinned; pruning removes expired evidence, orphan payloads and AI history and a byte cap removes the oldest unpinned actions. A Data & diagnostics UI shows usage, changes policy, prunes, deletes evidence with confirmation and exports diagnostics JSON. Deletion never touches source files and evidence deletion is explicit. Diagnostics exclude API keys, tokens, values, source content and payload content.
- **M4 exit audit boundaries.** Every visible Engine screen control is a command-palette entry, including controls inside open dialogs and search result options (`89e05e8`); detected-plan selection and crashed-node restarts are palette-accessible from `064987e`/`a8439c1`. The full populated-App accessibility/layout audit and all-view both-theme sign-off were completed on 2026-12-20 (see the [accessibility audit](docs/release/accessibility-audit.md)); the audit fixed dialog focus return (`8f14c86`), added a command-palette focus-trap test (`742f272`), and made the header responsive and the Structure/Capabilities surfaces light-themed (`14106ce`). The M4 final OCR review ran once with all critical/high findings fixed; accepted medium/low items and the audit's documented environment boundaries (AT-SPI tree smoke instead of Orca speech, text-only scaling not separately exercised, and the cross-origin preview iframe focus/shortcut boundary) are recorded. The first-run welcome, component gallery, search-answer side sheet, focus-visible/theme-entry polish and portal-scoped dialog/full-App axe audits were added after the review.
- **Known release/dependency limitations.** A combined full licence-text bundle for all Rust/npm dependencies, Java dependency vulnerability scanning and signed SBOM attestations remain open; the AUR PKGBUILD still needs a public source URL. Dependency policy (`deny.toml`), CycloneDX SBOMs, both npm audits, the OTel agent licence report and packaged notices are in place (`83b1247`).

### Manual walkthrough (M0–M2)

1. In the Engine window, enter the absolute path to `fixtures/web-sql` and select **Choose project**. The summary starts at zero while indexing runs in the background. Wait for the top-bar trigger to read **Index ready**, then open **Index** to inspect the file states, reasons, providers, diagnostics and every accounted file.
2. Choose **Search project**, press `Ctrl/Cmd+K`, or press `/` outside a text field. Try a natural-language question in Swedish or English, an identifier in Literal mode, or a `/regex/` in Regex mode. Results open the Code tab at the matching path and line. A missing model keeps BM25/literal/regex search available and offers download, retry and a local-directory path.
3. Switch to the **Structure** tab, select a file, then a symbol, and inspect its definitions, callers, callees and impact with provider/confidence labels. Choose **Open source** to read and highlight its line in the **Code** tab.
4. **Choose project → Start.** Entering the absolute path and pressing Enter (or picking a folder with **Choose project**) opens the project and shows the detected plan on the launch card: `Run package script dev with npm`, `npm run dev` and `Port 3000` — no Program, Port or Arguments fields and no Run plan panel. Press **Start**; it confirms the detected plan and launches the session in one action. **Customize launch** opens a dialog with the full plan editor (title, program, arguments, working directory, environment, ports, readiness and evidence) and the detected candidates, or the **Manual command** tab; edits are saved with **Save plan** and the card's **Start** then confirms the saved plan. The Session panel (`READY dev (npm) … http:3000`, logs, Restart/Stop) and the **Preview**/**Terminal** tabs appear only after the start.
5. The embedded **Preview** pane loads the app and injects the recorder; **Open in browser** remains as an external fallback. Click **Load order** on the fixture page. Keep the page open for about a second so the recorder's 700 ms idle timer can close the Action.
6. Back in Engine, the Action and its UI, network, backend and data steps should appear. Select a step to read and highlight its source in the code pane.
7. Use **Stop**, a node **Restart** in the Session panel, or close the window. Stop and close clean up the active session and its owned processes; crash leftovers are cleaned up on the next Engine start. A second Engine instance using the same data directory shows the startup error surface instead of the workspace.

The preview is embedded as a sandboxed iframe in M2; the system browser remains the external fallback. The minimal dark UI frame includes the Index dialog, the keyboard-first search overlay, the one-click launch card with the **Customize launch** dialog (holding the Run plan editor), the Session panel and the Preview/Terminal tabs (all after a start), the capability summary and a keyboard-operable Code/Structure tablist; the full keyboard keymap and final visual design were completed in M4/M5. The Code viewer now uses Shiki syntax highlighting for detected languages with a plain-text fallback.

## Known follow-ups

The M0 follow-ups that are now resolved are no longer tracked here: the gateway enforces exact loopback Host/Origin and deny-by-default CORS, the assembler reconciles an early `ActionEnded` until its `ActionStarted` arrives, the Engine holds a single-instance data-directory lock and stops session-owned processes, and startup failures are surfaced in the UI. Remaining 0.1 work before the final release:

- M3 added runtime adapters and the evidence/values layer; M4 added the AI explanation layer, provider profiles, remote consent, citations, local AI history, command palette/keymap/remapping, themes, status bar and retention/diagnostics. Packaging/release scaffolding and the final 0.1 release were completed in M5 to the extent available.
- The M2 terminal executes one program with a 600 s bound, a visible Stop path and failure reason; it is not an interactive PTY or shell. Program and arguments are separate, and no shell interpolation is performed.
- The preview proxy buffers non-WebSocket response bodies under a 5 s upstream timeout; the 64 MiB cap applies to request bodies, response bodies are not separately capped, and streaming/long-lived non-WebSocket responses are not proxied transparently.
- M2 ships no runtime adapter and no AI provider; capabilities report both as unavailable/not configured rather than claiming them.
- M2's single final whole-branch review is complete; all seven Important findings were fixed and verified. No second review was run.

## CI

`.github/workflows/ci.yml` runs a Linux/macOS matrix. It installs Node 24 and Rust, the Linux Tauri dependencies, Playwright Chromium, builds both frontend assets, and runs the same Rust, UI and fixture checks listed above. Dependency installation is the only networked setup; the tests themselves use loopback/local resources. Local verification was performed on Linux. The macOS job is part of the CI matrix but was not executed in this development environment; signing and notarization remain external release dependencies.

## Troubleshooting

- **`pkg-config` cannot find `webkit2gtk-4.1`.** Install the Tauri Linux prerequisites above and confirm `pkg-config --modversion webkit2gtk-4.1` succeeds. This is the most common first-build failure on a fresh Linux machine.
- **`engine-desktop` has no frontend assets / `ui/dist` is missing.** Run `npm --prefix ui run build` before Cargo. Tauri embeds the asset directory; `cargo check` without it is expected to fail.
- **Playwright cannot launch Chromium.** Run `(cd fixtures/web-sql && npx playwright install chromium)`. On Linux, `npx playwright install --with-deps chromium` also installs the browser's system libraries.
- **The fixture test panics about missing source maps.** Rebuild the fixture with `npm --prefix fixtures/web-sql run build` and confirm the emitted `dist/assets/*.js.map` exists. The e2e failure message points at the fixture README and prints the Story steps; keep the path-safety checks intact and fix the fixture's source-map layout if it is wrong.
- **An Action is still `Running` after a click.** The recorder ends an Action after network activity settles and 700 ms pass with no activity. Closing the browser page before that timer fires leaves the Action running; keep the page open briefly.
- **A previous session stayed behind after a crash.** Engine removes stale session records on the next start. The session record files live under the application data directory's `sessions/` folder.

## Contributing

Contributions are welcome! See [CONTRIBUTING.md](CONTRIBUTING.md) for the development setup, the checks CI runs and pull-request expectations, and [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) for community guidelines. Security issues: [SECURITY.md](SECURITY.md).

## License

Elucid is released under the [MIT License](LICENSE). Third-party notices, the OpenTelemetry Java agent licence report and CycloneDX SBOMs are under [docs/release](docs/release/) and are bundled with release packages under `notices/`.
