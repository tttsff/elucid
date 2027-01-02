<div align="center">

<img src="docs/media/logo.png" alt="Elucid logo" width="108" height="108" />

# Elucid

**Talk to your computer. Control everything. See what your code really does.**

A local-first AI desktop workspace with a hands-free voice agent that drives your real
screen, shell, files, browser, windows and apps on **Linux (Wayland/Hyprland)**, **macOS** and **Windows 10/11**.

<p>
  <a href="https://github.com/tttsff/elucid/actions/workflows/ci.yml"><img src="https://github.com/tttsff/elucid/actions/workflows/ci.yml/badge.svg?branch=main" alt="CI" /></a>
  <a href="https://github.com/tttsff/elucid/releases/latest"><img src="https://img.shields.io/github/v/release/tttsff/elucid?color=6366f1&label=release" alt="Latest release" /></a>
  <img src="https://img.shields.io/badge/platform-Linux%20%28Wayland%29%20%C2%B7%20macOS%20%C2%B7%20Windows-1f2937" alt="Platforms: Linux, macOS and Windows" />
  <img src="https://img.shields.io/badge/voice-SV%20%C2%B7%20EN%20%C2%B7%2075%20languages-0f766e" alt="Languages" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Source--Available-f59e0b" alt="License: Source-Available" /></a>
</p>

<p>
  <a href="#say-it-watch-it-happen"><strong>Examples</strong></a> ·
  <a href="#voice-mode"><strong>Voice mode</strong></a> ·
  <a href="#why-elucid"><strong>Why Elucid</strong></a> ·
  <a href="#the-workspace"><strong>Workspace</strong></a> ·
  <a href="#install"><strong>Install</strong></a> ·
  <a href="#models-and-ai"><strong>Models</strong></a> ·
  <a href="#privacy-and-safety"><strong>Privacy</strong></a> ·
  <a href="#for-developers"><strong>Build</strong></a>
</p>

<br />

<img src="docs/screenshots/workspace.png" alt="Elucid workspace: Story, source and preview side by side" width="100%" />

</div>

---

## One app. Three superpowers.

1. **Hands-free voice computer control.** Say *“Elucid”* from any app (or press a hotkey bound
   to `elucid --voice`). It listens locally, clicks real buttons via OCR, types Swedish and
   Unicode into any window, runs shell commands, edits any file, manages windows, saves
   instant routines, watches your screen in the background and answers out loud.
2. **A visual, source-linked coding workspace.** Open a project, click in the embedded
   preview and watch the real action flow from **UI → Network → Backend → Data** right beside
   the exact source lines, with hybrid code search, Git diff and commits, API client, terminal and Test
   Explorer built in.
3. **Voice Code: describe an app or 3D model by voice and watch it build live.** Describe a
   website, app or object; the coding model writes the files in real time while the live
   playground refreshes beside you. Pick any element on the page and ask for a change, fix
   console errors in one click, step back through snapshots, and build 3D parts, products or
   scenes in the built-in Elucid Form studio with PNG/SVG previews and GLB/STL/3MF/STEP
   export.

Zero telemetry. Local models optional and sha256-verified. Bring your own API key whenever
you want.

---

## Say it. Watch it happen.

| You say | What Elucid does |
| --- | --- |
| *“Press Reject all”* | Finds the button on your real screen (`click_text`, excluding Elucid’s own bar) and clicks it via 2-device `/dev/uinput`. |
| *Hold up a hand-drawn diagram* (Camera ON) | Reads boxes, arrows and text from your webcam and turns it into code, a Mermaid diagram or saved notes. |
| *“Next tab” / “Scroll down” / “Undo that” / “Switch to headphones”* | Executes instantly in English or Swedish with **zero AI calls**. |
| *“Dictate hello world” / “Diktera hej världen”* | Types straight into whatever window is focused (Swedish `åäö` supported), zero AI latency. |
| *“Why is my laptop loud?”* | Reads CPU load, RAM, disk, battery and top processes via read-only `system_info`. |
| *“Type freehand in my terminal”* | Focuses the terminal window and pastes layout-independently (Swedish `åäö`, symbols, quotes) with Enter. |
| *“Close LibreWolf”* | Finds the matching window and closes it cleanly (after asking first). |
| *“Check what’s inside `~/notes.txt`”* | Reads any file on your computer, even with no project open (secrets redacted). |
| *“Run `git status` and summarize it”* | Runs a real `bash` command with pipes, `&&`, globs and timeouts after approval. |
| *“When I say good morning, open Firefox and volume 40”* | Saves a zero-latency, zero-token voice routine you can trigger anytime. |
| *“Tell me when this build finishes”* | Watches a window, on-screen text or PID in the background (Wayland, macOS &amp; Windows) and tells you aloud. |
| *“Can you remind me to stretch in 50 minutes?”* | Schedules a persistent reminder with a desktop notification and spoken alert. |
| *“In the background, read example.com”* | Fetches the page via Obscura while keeping the mic open, then summarizes it out loud. |
| *“Öppna YouTube och sätt volymen på 40”* | Runs instantly in ~0.5 s with **no AI call** (rules in English and Swedish). |

---

## Voice Code

Open **Voice Code** from the top bar or the command palette. Create a new project (or open a
folder), choose a local or API coding model, then speak or type what you want. Elucid's agent
writes the files while a live local playground refreshes in real time.

- **Live web playground.** A loopback server serves the generated project instantly with
  desktop, tablet and phone viewports, reload, **Pick element** (click something in the preview
  and say *“make this bigger”*), console error capture with **Ask Elucid to fix**, and an
  **Open in browser** action. File writes inside the generated project are approved
  automatically; shell commands and everything else still ask.
- **3D modeling, built in.** Ask for a part, product or sculpture (*“make a 3D chess pawn”*,
  *“a mug with a handle”*). The model writes `model.form` in the Elucid Form language and the
  **3D** tab renders it live with quad/iso/front/back/left/right/top views, shaded/wire/section/
  scale styles, an SVG technical blueprint, watertightness/lint checks, part statistics, an
  editable script, and one-click GLB, GLTF, STL, OBJ, 3MF, STEP, SVG or PNG export to
  `exports/`.
- **Voice + text, spoken approvals.** The microphone uses the same local speech engine as
  Voice mode (TinyASR), replies are read aloud, and you can answer *“yes”* / *“no”* to approval
  questions. A snapshot is kept before every change in **Timeline** so you can restore any
  earlier version.
- **MiniCPM sees what is being built.** With a vision model such as Local MiniCPM-o 5.5, every
  Voice Code request carries a screenshot of the live preview (or the exact 3D render on the 3D
  tab), so you can say *“make that button blue”* or *“move the handle to the right”* and the
  model looks at what is actually on screen. The **See preview** toggle controls it, and the
  attached image is shown in the transcript.
- **Built on Elucid Form**, a pure-Rust polyhedral 3D kernel and pipe-language evaluator
  integrated into the app (no Blender, no GPU needed). It runs entirely on this computer.

<div align="center">
  <img src="docs/screenshots/voice-code.png" alt="Voice Code: voice transcript beside the live generated web preview" width="100%" />
  <br />
  <sub>Voice Code · describe it by voice, watch the live preview, ask for changes in real time</sub>
  <br /><br />
  <img src="docs/screenshots/voice-code-3d.png" alt="Voice Code 3D tab: studio render, geometry stats and GLB export" width="100%" />
  <br />
  <sub>Elucid Form 3D tab · studio render, watertight/lint checks, editable script and exports</sub>
</div>

## Voice mode

<div align="center">
  <img src="docs/media/voice-mode.gif" alt="Elucid voice mode: opening the floating bar and turning on real-time live camera vision with Live describe" width="100%" />
  <br />
  <sub><a href="docs/media/voice-mode.mp4">Watch full MP4 demo (18 s)</a></sub>
</div>

<br />

<table>
  <tr>
    <td width="50%" valign="top">
      <h3>Full desktop control</h3>
      Controls your real machine with zero <code>unsafe</code> Rust: <code>bash</code>/<code>PowerShell</code>
      shell, read/write any local file, list/focus/close/move/resize windows, OCR click coordinates
      (<code>grim</code>/<code>screencapture</code> + <code>tesseract</code>), exact absolute mouse clicks
      (<code>/dev/uinput</code> on Linux, Win32 on Windows), layout-independent typing
      (<code>wl-copy</code> or clipboard with restore), keyboard shortcuts and clipboard access.
    </td>
    <td width="50%" valign="top">
      <h3>Voice routines &amp; schedules</h3>
      Define instant shortcuts by voice (<em>“when I say work mode, …”</em>) and manage them
      right in Voice setup. One-shot and recurring reminders work in English and Swedish,
      persist across restarts, notify your desktop and speak aloud when voice mode is open.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>Background watchers</h3>
      Watch a window opening or closing, text appearing or disappearing on screen, or a
      process PID exiting. Works natively on <strong>Linux Wayland/Hyprland</strong>,
      <strong>macOS</strong> and <strong>Windows</strong>, notifying you both visually and out loud.
    </td>
    <td width="50%" valign="top">
      <h3>Fast, interruptible local speech</h3>
      TinyASR transcribes in-process across <strong>75 languages</strong>. Piper reads
      replies sentence by sentence on Linux (English &amp; Swedish, 30 to 100 ms per sentence);
      macOS uses system voices and Windows uses SAPI voices. Talk over Elucid or say
      <em>“stop”</em> to interrupt cleanly with echo cancellation.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>Delegate coding to another model</h3>
      Choose a local or API model under <strong>Voice setup → Coding tasks</strong>. When you ask
      for code in an open project, the voice model hands the task to that model, which reads and
      edits files and runs commands with your approval, then reports back in a short spoken summary.
    </td>
    <td width="50%" valign="top">
      <h3>Real-time live camera vision</h3>
      Click the <strong>Video</strong> icon right in the floating voice bar to stream live video
      from your webcam (5 fps, zero capture lag). Elucid sees what you hold up in real time,
      automatically describes new diagrams, sketches or objects as the scene changes
      (toggleable <em>Live describe</em>), and turns them into code or notes on demand.
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <h3>Wake word &amp; optional Voice ID</h3>
      Starts listening right away when opened, then sleeps after silence or <em>“sleep”</em>.
      Say <em>“Elucid”</em> once, talk hands-free for 5 minutes (configurable 1 to 60 min, or
      always on), then say <em>“sleep”</em>. Enable optional Voice ID (26 MB on-device
      WeSpeaker model) so commands, questions and spoken approvals must match your voice.
      Early actions are skipped whenever Voice ID is active.
    </td>
    <td width="50%" valign="top">
      <h3>Transparent, responsive bar</h3>
      Frosted-glass bar with live tool-step progress, a recent <strong>Voice history</strong>
      drawer (1-click Copy &amp; Re-run), ↑/↓ typing recall, rich approval cards showing the
      exact command/path/text, single <code>Esc</code> to deny an approval or close typing,
      1-click <strong>Copy</strong> on replies, live response latency readout, and a live
      <strong>Computer control</strong> readiness panel in Voice setup.
    </td>
  </tr>
</table>

<div align="center">
  <table>
    <tr>
      <td align="center"><img src="docs/screenshots/voice-setup.png" alt="Voice setup" /><br /><sub><strong>Voice setup</strong> · models, wake word, Voice ID, routines &amp; capabilities</sub></td>
      <td align="center"><img src="docs/screenshots/voice-mode.png" alt="Floating voice bar with live camera preview" /><br /><sub><strong>Floating bar &amp; live camera</strong> · LIVE preview, Live describe, Describe now, Turn into code, Save notes</sub></td>
    </tr>
  </table>
</div>

---

## Why Elucid

| Capability | Elucid |
| --- | --- |
| **Linux Wayland / Hyprland** | First-class native support (`/dev/uinput` absolute pointer, `hyprctl`, `grim`, `wl-copy`) |
| **macOS (Apple Silicon)** | Native WebKit shell, `osascript`, `screencapture`, `pbcopy`/`pbpaste`, Metal omni guide |
| **Windows 10/11** | Native `.exe` / `.msi` installers, PowerShell shell, Win32 mouse/keyboard/windows, SAPI speech, `ffmpeg` webcam |
| **Shell & any local file** | Full `bash -lc` (PowerShell on Windows) and read/write anywhere on disk, with or without a project |
| **OCR button clicking** | Built-in `screen_text` finds logical `(x, y)` coordinates on scaled displays |
| **Routines & watchers** | Zero-token custom routines + Wayland/macOS/Windows window, OCR and PID watchers |
| **Local AI + BYOK** | MiniCPM-o 5.5 Uncensored + TinyASR + Piper + WeSpeaker, current uncensored agent GGUFs (Qwen4, Qwen3.8, Muse-Glimmer, Gemma 4, Inkling, DeepSeek-V4-Pro, NVIDIA Dory 2.0 4B) with pinned vision projectors (mmproj), hardware recommendation and managed llama-server, or Anthropic / OpenAI / Gemini / DeepSeek / Kimi / MiniMax / Qwen / GLM / OpenRouter / Ollama / LM Studio |
| **Bilingual voice** | English and Swedish built in (plus 75 recognition languages) |
| **Full coding workspace** | Live UI-to-DB Story tracing, hybrid code search, editor, Git diff and commits, API client, terminal & tests |

---

## The workspace

<div align="center">
  <img src="docs/media/app-tour.gif" alt="Elucid app tour" width="100%" />
  <br />
  <sub><a href="docs/media/app-tour.mp4">Watch full MP4 app tour (54 s)</a></sub>
</div>

<br />

- **Story & live tracing.** Start a project and click inside the embedded preview. Follow
  every UI event, network request, backend span (OTLP, JVM/Spring, React) and SQL query
  beside the exact source lines, **Pin** important actions, filter by text, **Errors** or **Pinned**, and **Create test**
  to draft a browser or API test from the recording. A warning appears when the same query runs
  many times in one Story, and **Compare** shows what changed between two runs.
  **Other agents** can let Claude Code, Cursor, or another local agent read the same
  masked Stories. That access is off until the project turns it on, stays on this
  computer, and requires the project key.
- **Search & structure.** Hybrid semantic search with EmbeddingGemma 2 (optional), BM25,
  literal and regex search, literal find-and-replace with review/undo, Quick Open and LSP.
- **Editor, Agent, Git & tests.** CodeMirror editor with safe saves, 1-click **Copy ref** (`path:line`), Agent reply **Copy** and Markdown session export, Markdown preview, Git Changes with gutter marks,
  staging and commits (opt-in per project), Test Explorer (Vitest/JUnit) and log viewer.
- **API workspace.** Build HTTP requests with variables, keychain secrets and response checks,
  run a whole collection, import OpenAPI, cURL and Postman, and browse docs and history
  with explicit per-origin consent.
- **Multi-tab terminal.** Restorable searchable history (local, 7-day expiry, opt-in) with
  safe links and command status.
- **Plugins & remote hosts.** Capability-scoped daemon plugins (`plugin.json`) and SSH
  remote hosts verified with pinned host keys.
- **Phone & messaging.** Work fully from your phone through Telegram, Discord, Slack,
  Matrix/Element, Mattermost, Rocket.Chat, Zulip, ntfy, IRC or a token-protected
  bridge/webhook (WhatsApp, Signal, iMessage, …). Messages run in real Elucid agent
  sessions with projects, slash commands, pairing codes, approval buttons, image
  prompts for vision models, `/schedule` + `/tasks` scheduled agent runs and
  result delivery back to the chat. See [docs/messaging.md](docs/messaging.md).
- **Permission modes & project actions.** Choose **Supervised**, **Auto-accept
  edits** or **Full access** per agent session (also from the phone with
  `/permissions`), and share named project actions in a checked-in
  `elucid.json` with one-click run, captured output and preview links. See
  [docs/project-actions.md](docs/project-actions.md).
- **Parallel subagents.** The native agent's `run_subagents` tool starts up to
  three read-only subagents at once with fresh context and only the read-only
  project/web tools, then returns combined findings with file references. See
  [docs/subagents.md](docs/subagents.md).
- **Scheduled agent tasks.** Create read-only agent prompts that run once,
  daily, on weekdays or weekly from the Agent panel clock icon, or from a phone
  chat with `/schedule every weekday at 9 | Review open TODOs` and `/tasks`.
  Each run saves a normal `Scheduled: …` session, keeps run history, sends a
  desktop notification and delivers the answer back to the chat that created
  it. See [docs/scheduled-agent-tasks.md](docs/scheduled-agent-tasks.md).
- **Local uncensored models with vision.** Models & AI shows a hardware
  recommendation and one-click download/use for nine uncensored GGUF families
  and 32 quants (Qwen4 35B-A3B, Qwen3.8 27B, Muse-Glimmer 1.5 30B, Gemma 4
  26B-A4B/12B, Inkling 2 Mini, DeepSeek-V4-Pro Qwen3.5 9B/4B and NVIDIA Dory
  2.0 4B) with pinned SHA-256, quant selection, a managed llama-server,
  automatic local AI provider and pinned `mmproj` vision projectors so local
  models can read screenshots and photos. See
  [docs/local-models.md](docs/local-models.md).
- **Accessible & fast.** Command palette, remappable keymap, dark/light/high-contrast themes,
  focus-trapped dialogs and an automated axe-core accessibility suite.

<div align="center">
  <table>
    <tr>
      <td align="center"><img src="docs/screenshots/start.png" alt="Start screen" /><br /><sub><strong>Start screen</strong> · voice mode, models and recent projects</sub></td>
      <td align="center"><img src="docs/screenshots/models-and-ai.png" alt="Models & AI dialog" /><br /><sub><strong>Models &amp; AI</strong> · one-click local voice setup or any API key</sub></td>
    </tr>
  </table>
</div>

---

## Install

Prebuilt releases are built by CI for **Linux (x86_64)**, **macOS (Apple Silicon, macOS 11+)**
and **Windows 10/11 (x64)**, and attached to every
[GitHub release](https://github.com/tttsff/elucid/releases):
- **Linux:** `.deb`, `.rpm`, AppImage, Arch `.tar.gz` with `PKGBUILD`
- **macOS:** `.dmg` and `.app.tar.gz`
- **Windows:** `Elucid_<version>_x64-setup.exe` (NSIS installer) and `Elucid_<version>_x64_en-US.msi`
- **All platforms:** `SHA256SUMS` checksums

### Download for Windows 10/11

**Option A: one-line PowerShell installer** (downloads the latest `.exe`/`.msi`, verifies
SHA-256 against `SHA256SUMS` and launches the installer):

```powershell
irm https://raw.githubusercontent.com/tttsff/elucid/main/scripts/install.ps1 | iex
```

**Option B: manual download:**

1. Open the [latest release](https://github.com/tttsff/elucid/releases/latest).
2. Download **`Elucid_0.7.0_x64-setup.exe`** (recommended, ~42 MB) or **`Elucid_0.7.0_x64_en-US.msi`** (~60 MB).
3. *(Optional)* Verify the checksum against `SHA256SUMS`:
   ```powershell
   Get-FileHash .\Elucid_0.7.0_x64-setup.exe -Algorithm SHA256
   ```
4. Run the installer and launch **Elucid** from the Start Menu. You can also pass a project
   folder (`Elucid.exe C:\path\to\project`) or `--voice` to open voice mode directly.

> **Windows notes:** Elucid runs on Windows 10 (2004+) and Windows 11 (x64) using the built-in
> WebView2 runtime. Release builds are not code-signed yet, so if SmartScreen appears click
> **More info > Run anyway**. Voice computer control uses PowerShell, Win32 input/window APIs
> and SAPI voices; install `ffmpeg` (webcam) and `tesseract` (OCR / `click_text`) on your
> `PATH` for camera vision and screen-text clicking.

### One-line install (Linux / macOS)

```sh
curl -fsSL https://raw.githubusercontent.com/tttsff/elucid/main/scripts/install.sh | sh
```

Verifies `SHA256SUMS`, installs the app (`~/.local/share/elucid/` on Linux,
`~/Applications/Elucid.app` on macOS, clearing quarantine on the unsigned app only), and
adds `elucid` to `~/.local/bin`:

```sh
elucid                     # open Elucid
elucid --voice             # jump straight into the floating voice bar (great for a hotkey)
elucid /path/to/project    # open a project directly
elucid update              # update to the latest release
elucid --version           # print version
elucid stories list --project /path/to/project
                           # read masked Stories for another agent, when access is on
                           # set ELUCID_STORY_KEY to the project key shown in Elucid
elucid uninstall           # remove Elucid
```

<details>
<summary><strong>Or paste this prompt into your AI coding agent</strong></summary>

```text
Install Elucid on this computer from its official GitHub repository (tttsff/elucid).
1. Check my platform (Linux/macOS: `uname -s` and `uname -m`; Windows: PowerShell + 64-bit).
2. On Linux x86_64 or macOS Apple Silicon run:
   curl -fsSL https://raw.githubusercontent.com/tttsff/elucid/main/scripts/install.sh | sh
   It verifies SHA-256 against the release's SHA256SUMS and installs the app plus an
   `elucid` command in ~/.local/bin (on macOS Elucid.app in ~/Applications, clearing the
   quarantine flag for that app only, because the build is unsigned).
   On Windows 10/11 (x64) run in PowerShell:
   irm https://raw.githubusercontent.com/tttsff/elucid/main/scripts/install.ps1 | iex
   It downloads Elucid_<version>_x64-setup.exe (.exe/.msi) from the latest release,
   verifies SHA-256 against SHA256SUMS and launches the installer.
3. Linux/macOS: add ~/.local/bin to my PATH if needed, then confirm `elucid --version`.
   Windows: confirm Elucid is installed from the Start Menu (or `Elucid.exe --version`).
4. Tell me: Linux/macOS: `elucid` starts the app, `elucid --voice` opens voice mode,
   `elucid /path/to/project` opens a project, `elucid update` updates and
   `elucid uninstall` removes it. Windows: open Elucid from the Start Menu,
   `Elucid.exe C:\path\to\project` opens a project and `Elucid.exe --voice` opens voice mode.
   If my OS or CPU has no prebuilt package, build from source following
   https://github.com/tttsff/elucid#for-developers.
   Never skip checksum verification, and only download Elucid from
   https://github.com/tttsff/elucid.
```

See [docs/install-prompt.md](docs/install-prompt.md) for the full guide.

</details>

<details>
<summary><strong>Installer overrides &amp; macOS notes</strong></summary>

- Pin a version with `ELUCID_VERSION=v0.7.0`, change paths with `ELUCID_DIR`,
  `ELUCID_DATA_DIR` or `ELUCID_APP_DIR`, or install from a fork with `ELUCID_REPO=owner/repo`.
- **macOS:** Release builds are currently unsigned (Control-click → Open also works).
  TinyASR works out of the box; build `llama-omni-server` with Metal following
  [docs/macos.md](docs/macos.md) for local MiniCPM-o voice.
- **Linux AppImage:** Requires FUSE 2 (`libfuse2` / `libfuse2t64` on Debian/Ubuntu).
- **Windows:** `.exe` (NSIS) and `.msi` are unsigned; click **More info > Run anyway** if
  SmartScreen prompts. Install `ffmpeg` for webcam vision and `tesseract` for OCR / `click_text`.
  Terminal, plugins, remote hosts and runs all work in-process (no background daemon needed).

</details>

---

## Models and AI

Use local models, hosted APIs, or both. API keys live exclusively in the OS keychain.

| Model | Purpose | Where |
| --- | --- | --- |
| [TinyASR](https://huggingface.co/TelegramMessenger/TinyASR) | Fast in-process STT (75 languages) | On-device |
| [Piper](https://github.com/rhasspy/piper) | Low-latency streaming TTS (EN & SV) | On-device (Linux; system voices on macOS & Windows) |
| [WeSpeaker ResNet34](https://huggingface.co/onnx-community/wespeaker-voxceleb-resnet34-LM) | Optional Voice ID (26 MB, fingerprint only) | On-device |
| [MiniCPM-o 5.5 Uncensored](https://huggingface.co/AtomicChat/MiniCPM-o-5_5-Uncensored-GGUF) | Local omni chat, vision & speech · six quants, recommended from your hardware | On-device ([guide](docs/local-omni-voice.md)) |
| Local uncensored agent models | Qwen4 35B-A3B, Qwen3.8 27B, Muse-Glimmer 1.5, Gemma 4, Inkling 2 Mini, DeepSeek-V4-Pro 9B/4B, NVIDIA Dory 2.0 4B · 32 quants · vision via mmproj | On-device ([guide](docs/local-models.md)) |
| [EmbeddingGemma 2](https://huggingface.co/google/embeddinggemma-2) | Hybrid semantic code search | On-device |
| Anthropic / OpenAI / Gemini / OpenRouter / xAI / Mistral / Groq / Together / Perplexity | Cloud models | Your key |
| DeepSeek / Moonshot Kimi / MiniMax / Alibaba Qwen / Zhipu GLM / ByteDance Doubao / Baidu ERNIE / 01.AI Yi / SiliconFlow / Tencent Hunyuan / iFlytek Spark | Chinese cloud models (OpenAI-compatible) | Your key |
| Ollama / LM Studio / llama.cpp / Strata / custom | Local OpenAI-compatible servers | Your endpoint |

**Hardware-based MiniCPM choice.** Elucid reads the CPU, RAM, GPU memory (including unified
memory on AMD APUs and Apple Silicon) and free disk space, then recommends the best quant that
fits — from AD Q5_K_M (closest to the original) through the Q4_K_M default to AD/GSQ-RCO IQ2_M
for smaller machines. Pick another quant in the Models & AI card at any time; voice, vision,
TTS and Token2Wav files are shared between quants and reused.

---

## Privacy and safety

- **Local by default.** No telemetry. Indexes, sessions, terminal history, routines and
  schedules live on your machine (`~/.local/share/dev.engine.desktop` on Linux, `~/Library/Application Support/dev.engine.desktop` on macOS, `%APPDATA%\dev.engine.desktop` on Windows).
- **Explicit approvals.** Shell commands, file reads/writes outside a project, closing
  windows, clipboard access and keyboard/mouse input ask for approval with the exact
  command/path/text shown. Single `Esc` denies immediately.
- **Echo-safe approvals & Voice ID.** A spoken *“yes”* while Elucid is still reading an
  approval prompt aloud is ignored. Early actions are skipped whenever Voice ID is active.
- **Password-manager shield.** `1Password`, `Bitwarden`, `KeePassXC`, `gnome-keyring`,
  `kwallet`, `seahorse`, `Enpass`, `Proton Pass`, `Dashlane` and `LastPass` are excluded
  from OCR and screen watchers.
- **Secrets & Git safety.** API keys live in the OS keychain, captured values are redacted
  and opt-in, Git access is opt-in per project and read-only until you also allow staging and commits, which never run your Git hooks and are never available to the agent, and remote hosts require pinned SSH
  host keys.

---

## For developers

<details>
<summary><strong>Workspace layout</strong></summary>

```text
apps/desktop/src-tauri   Tauri 2 desktop shell (`elucid`), permissions, IPC and lifecycle
crates/engine            Core runtime: agent, voice, computer control, routines, schedules
crates/speech            Audio capture, playback and acoustic echo cancellation
crates/store             SQLite store (WAL + busy_timeout)
crates/ai                Provider clients (Anthropic, OpenAI, Gemini, OpenAI-compatible)
crates/form-core         Pure-Rust 3D modeling kernel, renderer and exporters (Elucid Form)
crates/form-lang         Elucid Form pipe-language evaluator
crates/search            EmbeddingGemma 2 + BM25 hybrid code search
crates/testing           Vitest / JUnit / CTRF discovery and runner
crates/secrets           Secret scanning and redaction
ui/                      React 19 + TypeScript + Vite frontend
agents/                  Browser recorder and JVM OpenTelemetry extension
```

</details>

<details>
<summary><strong>Build from source</strong></summary>

Prerequisites: **Rust 1.100.1** (`rust-toolchain.toml`), **Node.js 24+**, **JDK 21 + Maven**
(for the bundled JVM agent), WebKitGTK 4.1 deps on Linux, Xcode CLI tools on macOS, or
**Visual Studio C++ Build Tools + WebView2** on Windows 10/11.

```sh
npm ci --prefix ui
npm --prefix ui run build
scripts/prepare-jvm-agent.sh
mvn -B -q -DskipTests -f agents/jvm/pom.xml package
cargo build --release -p engine --bin engine-daemon
cargo run --release -p elucid
```

Optional tools for full voice computer control (all auto-detected): on Linux `hyprctl`,
`grim`, `tesseract`, `wl-copy`/`wl-paste`, `/dev/uinput` write access with `python3`
(or `wtype`/`ydotool`/`xdotool`), `wpctl`/`pactl`, `busctl`, `brightnessctl`, `notify-send`;
on Windows `ffmpeg` (webcam) and `tesseract` (OCR). On Windows, run the script steps in Git
Bash or WSL and build with `cargo build --release -p elucid`.

</details>

<details>
<summary><strong>Testing and quality gates</strong></summary>

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check licenses
npm --prefix ui run lint
npm --prefix ui test -- --run
npm --prefix ui run build
```

</details>

<details>
<summary><strong>Troubleshooting</strong></summary>

- **Missing `ui/dist`:** run `npm --prefix ui run build` before building the desktop crate.
- **Missing daemon or JVM resources:** run the resource steps under *Build from source*.
- **No clicks/typing on Wayland:** ensure your user can write `/dev/uinput` (or install
  `wtype`/`ydotool`). Check **Voice setup → Computer control** for live backend status.
- **Windows SmartScreen or missing OCR/camera:** click **More info > Run anyway** for the
  unsigned installer; install `ffmpeg` (webcam) and `tesseract` (OCR) and add them to `PATH`.
  Windows runs everything in-process; the Unix session daemon is not needed.
- **Legacy compatibility names:** `dev.engine.desktop`, `engine.db`, `engine-daemon` and
  `crates/engine` are preserved internally so existing data, models and installs keep working.

</details>

---

## Contributing

Bug reports, ideas, docs fixes and pull requests are welcome. Read
[CONTRIBUTING.md](CONTRIBUTING.md), [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md) and
[SECURITY.md](SECURITY.md) before opening a PR.

## License

Elucid is licensed under the [Elucid Source-Available License](LICENSE):

- **Free to run** on your own computer for personal, non-commercial use.
- **Free to read, fork and contribute** pull requests back to this repository.
- **No selling, redistribution or commercial use** without prior written permission.

Third-party notices and CycloneDX SBOMs live in [docs/release](docs/release/).

<div align="center">
  <br />
  <sub>Made by <a href="https://github.com/tttsff">tttsff</a> · <a href="https://github.com/tttsff/elucid/releases">Releases</a> · <a href="CHANGELOG.md">Changelog</a></sub>
</div>
