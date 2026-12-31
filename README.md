<p align="center">
  <img src="docs/media/logo.png" alt="Elucid logo" width="120" height="120" />
</p>

<h1 align="center">Elucid</h1>

<p align="center">
  <strong>Talk to your computer. See what your app is really doing.</strong><br />
  A local-first AI desktop workspace with a hands-free voice and screen agent built in.
</p>

<p align="center">
  <a href="https://github.com/tttsff/elucid/actions/workflows/ci.yml"><img src="https://github.com/tttsff/elucid/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Source--Available-f59e0b.svg" alt="License: Source-Available" /></a>
  <a href="https://github.com/tttsff/elucid/releases"><img src="https://img.shields.io/github/v/release/tttsff/elucid?include_prereleases&amp;label=release" alt="Latest release" /></a>
  <img src="https://img.shields.io/badge/platforms-Linux%20%C2%B7%20macOS-8b97aa.svg" alt="Platforms: Linux and macOS" />
</p>

Elucid is a local-first AI desktop workspace with a hands-free voice and screen agent built in. Talk to your computer: say “Elucid” to wake it, keep talking hands-free, teach it your voice, set commands for later and have it read the web in the background. It listens, looks at your screen when you ask, answers out loud and helps you work on your project, with local TinyASR and MiniCPM-o models or any provider you choose. Beneath the conversation it also shows what actually happens when you use a project, from a UI event through the network and backend code to data, side by side with the source it came from. The preview browser and recorder, source-linked Story, code search and editing, API workspace, plugins and terminal all live on your machine with no telemetry.

<p align="center">
  <a href="#whats-new">What's new</a> ·
  <a href="#voice-mode">Voice mode</a> ·
  <a href="#features">Features</a> ·
  <a href="#screenshots">Screenshots</a> ·
  <a href="#app-tour">App tour</a> ·
  <a href="#install">Install</a> ·
  <a href="#models-voice-and-ai-providers">Models and AI</a> ·
  <a href="#build-from-source">Build from source</a> ·
  <a href="#testing-and-quality-gates">Testing</a> ·
  <a href="#contributing">Contributing</a>
</p>

![Elucid workspace: Story, source and preview side by side](docs/screenshots/workspace.png)

## What's new

- **Full computer control by voice (Linux Wayland/Hyprland & macOS).** Run shell commands
  (`bash`), read or write any local file, list/focus/close/move/resize windows, read text on
  screen with OCR click coordinates (`grim` + `tesseract`), click/scroll/drag with exact
  absolute coordinates (`/dev/uinput`), type in any keyboard layout (including Swedish `åäö`),
  read/write the clipboard, and manage reminders.
- **Voice routines.** Say “when I say good morning, open Firefox and open YouTube” to save a
  zero-latency, zero-token shortcut, or manage routines in Voice setup.
- **Background watchers (Wayland & macOS).** “Tell me when this build finishes” watches a
  window, on-screen text, or a PID in the background and notifies you aloud when it happens.
- **Hands-free voice with tighter safety.** Wake word (“Elucid”), optional Voice ID (blocks
  early actions until verified), spoken approvals that never self-approve while reading aloud,
  a password-manager privacy shield for OCR, live tool activity, rich approval cards, 1-click
  copy, and response latency readouts.
- **Commands for later & background reading.** “Can you remind me to stretch in 50 minutes?”,
  recurring daily/weekday reminders, and “in the background, read example.com” via Obscura.

## Features

- **Voice and screen agent.** Hands-free always-on-top voice bar with a wake word (“Elucid”), optional Voice ID, instant local commands in English and Swedish, a fast on-device voice (Piper) that reads answers sentence by sentence and can be interrupted by talking over it, scheduled commands and reminders, background web reading, local speech-to-text (TinyASR, 75 languages), the local MiniCPM-o 5.5 omni model that sees your screen, answers and speaks, or any API provider with your own key. Drive the agent by voice, approve writes and commands out loud, pause listening or stop screen viewing with one click, and dictate in the composer. Long answers are spoken in full with a 65,536-token voice context.
- **See a real action end to end.** Open a project, start it in one click (or with a custom manual command) and click in the embedded preview. Elucid records the browser action, network calls, backend spans (OTLP, JVM/Spring, React adapter) and database/SQL steps, then shows them as a Story beside the exact source lines.
- **Search and understand the codebase.** Hybrid semantic search with EmbeddingGemma 2 (optional download; BM25, literal and regex search always work), literal find-and-replace with review and in-session undo, structure/architecture overview, Quick Open and optional LSP.
- **Edit, run and test.** Read-only source view with Shiki highlighting, file explorer and editor (CodeMirror) with safe saves, Markdown preview, a read-only Changes (Git) view with opt-in trust and Git gutter marks, a multi-tab terminal workspace with restorable history, Test Explorer (Vitest/JUnit) and session logs/restart/stop.
- **AI where you want it.** Any provider: Anthropic, OpenAI, Google Gemini, OpenRouter, Ollama, LM Studio, llama.cpp/Strata or a custom OpenAI-compatible endpoint. Explain actions/steps/files with citations, or hand work to a coding agent with per-action approvals and session-wide undo. API keys live in the OS keychain.
- **Native API workspace.** Build HTTP requests with variables and secrets, import OpenAPI specs, browse docs and history, with explicit consent before contacting a new origin.
- **Local plugins and remote hosts.** A small plugin catalog in the session daemon: add a `plugin.json` manifest, grant only the capabilities you trust, enable it and run its commands (also in the command palette); see `fixtures/plugin-example/plugin.json`. Remote hosts are paired by pinning their SSH host key, verified through the system `ssh` client with strict host-key checking; revoke at any time. Both catalogs persist in the daemon data directory.
- **Multi-tab terminal with restorable history.** Shell tabs with search and safe links; with "Remember terminal history" on, closed/idle sessions are saved locally (bounded, 7-day expiry) and offered as a searchable, read-only view that can open a fresh shell.
- **Keyboard-first and accessible.** Command palette for everything, remappable keymap, dark/light/high-contrast themes, focus-trapped dialogs and an axe-core accessibility suite.
- **Local and private by default.** Data stays on your machine; captured values are off by default and redacted at capture time; remote endpoints require explicit consent; model downloads are sha256-verified.

## Voice mode

Elucid's voice mode is a voice and screen agent that lives in a compact bar pinned above
your other windows. Talk to it while you work: it hears you, looks at your screen when you
ask, answers out loud and can drive the coding agent, without leaving the app in front of
you.

![Elucid voice mode: voice setup and the compact voice bar](docs/media/voice-mode.gif)

[Watch the voice mode demo as MP4](docs/media/voice-mode.mp4) (21 s).

| Voice setup (TinyASR + MiniCPM-o) | Compact voice bar |
| --- | --- |
| ![Voice setup](docs/screenshots/voice-setup.png) | ![Compact voice top bar](docs/screenshots/voice-mode.png) |

- **No project needed.** Start voice mode from the start screen, or bind `elucid --voice` to
  a key in your desktop: it opens the bar, and the same key closes it again.
- **Wake word.** Say “Elucid” once, then keep talking for five minutes without saying it again
  (1 to 60 minutes, or off to listen always). Say “sleep” to end the session. The name is not in
  the recognizer's vocabulary, so it is expected while Elucid waits for it, and mentions such
  as “the Elucid team” are not mistaken for it.
- **Voice ID (optional).** Read three sentences aloud and Elucid learns your voice from a 26 MB
  on-device model. Only a small fingerprint is stored, never the audio. With Voice ID on,
  commands, questions and spoken yes/no must sound like you.
- **Commands for later.** Say “in 20 minutes, remind me to stretch”, “at 15:30 open the
  calendar” or “every weekday at 9, open YouTube”. Plain commands run on time; anything else
  becomes a desktop notification (and is read aloud when voice mode is open).
- **Reads the web in the background.** “In the background, read example.com and tell me what
  it says” (or “sök på nätet efter …”) fetches the page through Obscura when it is installed and
  otherwise directly, while you can keep talking. Only the page text is handed to your model.
- **What can I say?** Ask for help, or say “vad kan jag säga”, to hear a few examples.
- **Hears you as you speak.** TinyASR runs in-process in 75 languages. Words show while you
  say them, and a finished sentence is told from a pause for thought.
- **Plain commands need no model.** "Open YouTube", "set the volume to 40", "next song",
  "workspace two", "what time is it": understood by rules, in English and Swedish, and
  done about half a second after you stop talking. "Open the calendar and ..." opens it
  while you are still talking.
- **Answers at once, and can be interrupted.** On Linux a small voice (Piper, Swedish and
  English, 153 MB) reads each sentence as soon as it is written; macOS uses its own voices.
  Say "stop" or just talk over it: Elucid takes its own voice out of the microphone, so it
  hears you through the speakers.
- **A local omni model that sees the screen.** MiniCPM-o 5.5 adds chat, vision and speech
  on your own machine (Linux Vulkan, macOS Metal build steps in
  [local omni voice](docs/local-omni-voice.md) and [docs/macos.md](docs/macos.md)).
- **Bring your own key, or stay fully local.** Voice setup has presets for Anthropic,
  OpenAI, Google Gemini, OpenRouter, Ollama, LM Studio and any OpenAI-compatible server.
  Keys are stored in the OS keychain.
- **Full computer control, approval-aware.** Voice can run shell commands, read/write any
  local file (even with no project open), inspect/focus/close/move/resize windows, find
  on-screen buttons with OCR (`screen_text`), type layout-independently (including Swedish
  `åäö`), press shortcuts, click/scroll/drag, access the clipboard, create reminders, save
  routines, and watch windows/screen text/PIDs in the background (Wayland and macOS). Live
  tool progress shows in the bar, risky actions require explicit approval with full details
  (single `Esc` denies), password managers are excluded from OCR, and a spoken “yes” over
  an approval prompt being read aloud is ignored. Voice setup shows live backend readiness
  on your machine.
- **Dictation everywhere.** Use Dictate in the Agent composer for quick prompts, or start
  voice mode from the top bar or command palette for hands-free work.
- **Private by default.** No telemetry. With local models, audio and screen captures never
  leave your machine.

Exit voice mode with one click; Elucid restores the normal window and keeps your session.

## Screenshots

| Start screen | Models & AI |
| --- | --- |
| ![Start screen](docs/screenshots/start.png) | ![Models & AI dialog](docs/screenshots/models-and-ai.png) |

## App tour

![Elucid app tour: Story and source, code, structure, editor, agent, command palette, themes and starting a project](docs/media/app-tour.gif)

[Watch the app tour as MP4](docs/media/app-tour.mp4) (54 s).

## Install

Elucid runs on Linux (x86_64, WebKitGTK 4.1) and macOS 11+ (Apple Silicon, system WebKit).
Prebuilt bundles are built by CI (`.github/workflows/ci.yml`) and attached to every release
on the [releases page](https://github.com/tttsff/elucid/releases): `.deb`, `.rpm`, AppImage
and Arch source (`.tar.gz` with `PKGBUILD`) for Linux, and `.dmg` plus an `.app` archive for
macOS. The `.deb` and `.rpm` declare their runtime dependencies; the AppImage needs FUSE 2
(`libfuse2`/`libfuse2t64` on Debian/Ubuntu).

### Install with curl

Linux (x86_64) and macOS (Apple Silicon):

```sh
curl -fsSL https://raw.githubusercontent.com/tttsff/elucid/main/scripts/install.sh | sh
```

The script downloads the latest release, verifies its SHA-256 against the release's
`SHA256SUMS`, installs the AppImage payload under `~/.local/share/elucid/` (Linux) or the
`.app` bundle into `~/Applications` (macOS), clears the quarantine flag on the unsigned
macOS build for that app only, and adds an `elucid` command to `~/.local/bin`:

```sh
elucid            # start Elucid
elucid update     # download and install the latest release
elucid --version  # print the installed version
elucid --help     # usage
elucid uninstall  # remove the app and the command
```

Set `ELUCID_VERSION=v0.1.0` to pin a release, `ELUCID_DIR` (command directory),
`ELUCID_DATA_DIR` (Linux payload) or `ELUCID_APP_DIR` (macOS applications) to change
locations, or `ELUCID_REPO=owner/repo` when installing from a fork. Intel Macs and Linux
arm64 build from source (see below).

Open a project directly from the command line (or with macOS "Open with"):

```sh
elucid /path/to/project
elucid --project /path/to/project
```

### Install with your AI agent

Paste this prompt to a coding agent with shell access (Claude Code, Codex, Cursor, Gemini
CLI, opencode or similar) and it will install Elucid for you:

```text
Install Elucid on this computer from its official GitHub repository (tttsff/elucid).
1. Check my platform with `uname -s` and `uname -m`.
2. On Linux x86_64 or macOS Apple Silicon run:
   curl -fsSL https://raw.githubusercontent.com/tttsff/elucid/main/scripts/install.sh | sh
   It verifies SHA-256 against the release's SHA256SUMS and installs the app plus an
   `elucid` command in ~/.local/bin (on macOS Elucid.app in ~/Applications, clearing the
   quarantine flag for that app only, because the build is unsigned).
3. Add ~/.local/bin to my PATH if needed, then confirm `elucid --version` works.
4. Tell me: `elucid` starts the app, `elucid /path/to/project` opens a project,
   `elucid update` installs the latest release and `elucid uninstall` removes it.
   If my OS or CPU has no prebuilt package, build from source following the
   "Build from source" section of https://github.com/tttsff/elucid#build-from-source.
   Never skip the checksum verification, and only download Elucid from
   https://github.com/tttsff/elucid.
```

The full copy-paste version with platform notes is in
[docs/install-prompt.md](docs/install-prompt.md).

### macOS notes

Elucid runs on macOS 11+ using the system WebKit. Release builds are not signed or
notarized yet (signing requires an Apple Developer account); the curl installer clears the
quarantine flag for the installed app, and Control-click → Open also works. The local voice
model server (`llama-omni-server`) is built with Metal from source instructions in
[docs/macos.md](docs/macos.md); TinyASR speech-to-text works out of the box.

## Getting started

1. **Pick models (optional).** On first run the **Models & AI** dialog opens with one-click
   downloads for EmbeddingGemma 2 (semantic search) and the local voice models, or connect
   Anthropic, OpenAI, Gemini, OpenRouter, Ollama, LM Studio or any OpenAI-compatible
   endpoint. Code search (BM25, literal, regex), editing and the workspace work without any
   downloads; the agent needs a provider or a local model.
2. **Open a project.** Choose a folder on the start screen or pass it on the command line.
   Elucid indexes it in the background and shows structure, search and code.
3. **Start it and click around.** Start the project from the toolbar (one-click detected
   plan or a manual command) and use the embedded preview. Each interaction becomes a
   **Story** with UI, network, backend and data steps linked to source.
4. **Or ask the agent.** Ask/Plan modes are read-only; Build asks for approval before every
   file write and command, with session-wide undo.
5. **Go hands-free.** Start voice mode for a compact always-on-top bar that listens, sees
   the screen when asked, and reads approvals aloud.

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

## Privacy and security

- **Local by default.** Projects, indexes, sessions, terminal history and settings live on
  your machine in the application data directory (for example
  `~/.local/share/dev.engine.desktop` on Linux and
  `~/Library/Application Support/dev.engine.desktop` on macOS). There is no telemetry.
- **Capture is redacted and opt-in.** Captured request/response values are off by default
  and redacted at capture time; remote endpoints, providers and API origins require
  explicit consent; external links are confirmed and remote images stay blocked.
- **Secrets stay in the OS keychain.** Provider API keys and API-workspace secrets are
  stored in the OS keychain, never in project files or logs.
- **Safe edits and desktop control.** Git is read-only and opt-in per project, and Elucid
  never writes to Git. Find-and-replace is literal only. Shell commands, file writes, local
  file reads, closing windows, clipboard access, and keyboard/mouse input require explicit
  approval with full command/path/text shown. Password managers are excluded from OCR and
  screen watchers, early actions are skipped when Voice ID is enabled, and spoken approvals
  cannot fire while Elucid is still reading the prompt aloud. Plugins receive only the
  capabilities you grant, and remote hosts require pinned SSH host keys.

## Workspace layout

```text
apps/desktop/src-tauri   Tauri 2 desktop shell (Cargo package `elucid`), permissions, IPC and shutdown
agents/browser           Out-of-tree browser recorder injected by the preview proxy
agents/jvm               JVM agent, Spring/React adapters and OpenTelemetry build tooling
crates/                  Rust workspace (see below)
ui/                      React 19 + TypeScript + Vite frontend
fixtures/                Owned reference projects used by tests and demos
docs/                    Platform and voice guides, third-party notices and SBOMs
.github/workflows        Linux/macOS CI, packaging and release publishing
```

Rust crates: `domain` (IDs, Actions, Steps, Stories, source references), `code` (file
accounting, decoding, UCM assembly), `ucm` (Universal Code Model graph and queries),
`store` (SQLite persistence and index snapshots), `evidence` (OTLP normalization, source
maps, action assembly), `gateway` (loopback ingest and preview proxy), `languages`
(bundled grammar pack, detection and optional LSP), `search` (chunking, BM25/hybrid/
literal/regex retrieval and EmbeddingGemma 2 runtime), `http` (native API requests with
policy, DNS-pinned execution and approval boundary), `launch` (process supervision and
crash-safe session records), `speech` (native capture and OpenAI-compatible STT/TTS),
`plugin`, `remote`, `noca`, `workspace`, `adapters` and the `engine` facade plus
`engine-daemon` binary.

More detail is in the [UI README](ui/README.md), [launch README](crates/launch/README.md),
[languages README](crates/languages/README.md), [search README](crates/search/README.md)
and [reference fixture README](fixtures/web-sql/README.md).

## Build from source

### Prerequisites

- Rust with `rustup`; the repository pins **Rust 1.100.1** in `rust-toolchain.toml` and
  needs `rustfmt` and `clippy`.
- **Node.js 24 or newer** and npm.
- **JDK 21** and **Maven** (for the bundled JVM agent resources and JVM test suites).
- A graphical session to run the Tauri window; automated tests do not need a display.
- Playwright Chromium for fixture browser tests:
  `(cd fixtures/web-sql && npx playwright install chromium)`.
- Linux also needs the Tauri 2 webview and build prerequisites. On Debian/Ubuntu:

```sh
sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
  librsvg2-dev libxdo-dev libssl-dev libasound2-dev pkg-config patchelf
```

On Arch/CachyOS install `webkit2gtk-4.1`, `gtk3`, `librsvg`, `pkgconf`, `patchelf` and
`base-devel`. macOS uses the system WebKit and needs the Xcode command-line tools.

### Build and run

Run from the repository root:

```sh
# Frontend assets (embedded by the desktop shell at compile time)
npm ci --prefix ui
npm --prefix ui run build

# Resources the desktop shell bundles (OpenTelemetry Java agent and JVM extension)
scripts/prepare-jvm-agent.sh
mvn -B -q -DskipTests -f agents/jvm/pom.xml package

# Release daemon and the desktop app
cargo build --release -p engine --bin engine-daemon
cargo run --release -p elucid
```

Run the built binary directly, or with a project to open on start:

```sh
target/release/elucid /path/to/project
```

To produce installers locally (same command CI uses):

```sh
cd apps/desktop
../../ui/node_modules/.bin/tauri build --ci
```

For fixture development also install and build the reference fixtures:

```sh
npm ci --prefix fixtures/web-sql && npm --prefix fixtures/web-sql run build
npm ci --prefix fixtures/web-generic && npm --prefix fixtures/web-generic run build
```

## Testing and quality gates

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
npm --prefix ui test -- --run
npm --prefix ui run lint
npm --prefix ui run build
```

CI additionally runs the fixture browser flow (`npm --prefix fixtures/web-sql run test:e2e`)
and the JVM/Spring/React adapter suites (JDK 21 + Maven). `.github/workflows/ci.yml` runs
the matrix on Linux and macOS, packages the installers and publishes a draft GitHub
release (with `SHA256SUMS`) for every `v*` tag.

## Troubleshooting

- **`pkg-config` cannot find `webkit2gtk-4.1`.** Install the Linux prerequisites above and
  check `pkg-config --modversion webkit2gtk-4.1`.
- **Tauri reports missing frontend assets (`ui/dist`).** Run `npm --prefix ui run build`
  before any Cargo command that builds the desktop shell.
- **Tauri reports a missing resource (`target/release/engine-daemon`, JVM agent or JVM
  extension).** Run the resource steps in [Build and run](#build-and-run) first.
- **Playwright cannot launch Chromium.** Run
  `(cd fixtures/web-sql && npx playwright install chromium)` (add `--with-deps` on Linux).
- **A previous session stayed behind after a crash.** Elucid removes stale session records
  on the next start; they live under the application data directory's `sessions/` folder.

## Contributing

Contributions are welcome! See [CONTRIBUTING.md](CONTRIBUTING.md) for the development setup,
the checks CI runs and pull-request expectations, and
[CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) for community guidelines. Security issues:
[SECURITY.md](SECURITY.md).

## License

Elucid is source-available under the [Elucid Source-Available License](LICENSE).
Anyone may download, build and run Elucid freely on their own computer for personal,
non-commercial use, and fork the repository to submit pull requests or bug reports.
Selling, redistributing or commercial use requires explicit written permission from the
copyright holder. Third-party
notices, the OpenTelemetry
Java agent licence report and CycloneDX SBOMs are under [docs/release](docs/release/) and
are bundled with release packages under `notices/`.

The application identifier (`dev.engine.desktop`) and crate and binary names such as
`engine-daemon` are kept for compatibility with existing installs and scripts.
