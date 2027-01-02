# Changelog

All notable changes to Elucid are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/); versions follow
[Semantic Versioning](https://semver.org/).

## [Unreleased]

## [0.11.0] - 2027-01-02

### Added
- **Parallel read-only subagents (`run_subagents`):** the native agent can start up to 3 fresh-context subagents at once with only read-only project/web tools (`read_file`, `list_files`, `search_project`, and enabled `web_search`/`web_open`/`web_snapshot`). Each has at most 8 tool rounds and 4000-character prompts; writes, shell commands, web actions, nested subagents and approvals are impossible by construction, disallowed tool calls are rejected, usage is metered on the session, cancellation stops in-flight subagents, and findings return as one bounded tool result with per-subagent status and metadata. Docs: `docs/subagents.md`.
- **Scheduled agent tasks:** persistent once/daily/weekdays/weekly read-only agent prompts with a **Scheduled agent tasks** dialog in the Agent panel (create, next run, last status, Run now, Remove, recent runs) and phone commands `/schedule <when> | <prompt>`, `/tasks` and `/tasks cancel <id>`. Runs claim tasks before execution, open the task's project if needed, save a normal Ask-mode session titled `Scheduled: …`, keep the last 50 runs with output and errors, send a desktop notification, and deliver the title + answer back to the originating chat (or record a delivery error). Remote default providers require explicit consent in the UI; tasks run while Elucid is open. Docs: `docs/scheduled-agent-tasks.md`.
- **Local vision via pinned mmproj projectors:** all eight existing local uncensored model families now include their exact-size, SHA-256-pinned `mmproj` file (e.g. 0.37 GB for DeepSeek 4B, 0.18 GB for Gemma 4 12B). Downloads are resume-safe and verified with the quant, llama-server receives `--mmproj`, and the OpenAI-compatible local provider accepts image data URLs for Agent, Voice Code and chat-app images. The Models & AI card shows a **Vision** badge and projector size.
- **NVIDIA Dory 2.0 4B Uncensored:** new ninth local model family (OpenMDW-1.1, abliterated) with Q4_K_M, Q5_K_M, Q6_K and Q8_0 quants, pinned hashes and size notes; requires a recent `llama.cpp` build with Dory 2.0 support.
- **Research snapshot and docs:** `docs/trends-2027.md` compares the newest harnesses (jcode, ECC, Omnigent, Lody, dsh-Go, ACP, herdr, Emdash, NanoClaw/OpenClaw, Qwen Code/Claude Code/Codex/OpenCode), reviews the January 2027 model landscape and lists remaining gaps (ACP/meta-harness, structured `ask_user`, shared memory, model failover, headless daemon, live sharing, MCP elicitation/import).

### Tests
- New live engine integrations: `agent_tasks_live` (one-off and recurring runs, session history, run-now, removal, invalid schedules), `subagents_live` (real concurrent HTTP provider requests, real file reads, write refusal with no approvals or file change, invalid task list), and a Telegram `/schedule` + `/tasks` run with outbound chat delivery in `messaging_live`.
- Real local-model live test upgraded: downloads DeepSeek-V4-Pro-Qwen3.5 4B Q3_K_M plus its 0.37 GB Q8_0 projector, verifies both hashes, asks the model for `OK`, sends a generated red PNG through `image_url` and expects `red`, then runs a full agent Ask turn with that image attached and verifies the answer.
- UI tests added for `ScheduledTasksDialog` (list/run/remove and remote-consent scheduling) and the local Vision badge; existing UI suites stay green.

## [0.10.0] - 2027-01-02

### Added
- **Permission modes per agent session:** choose **Supervised** (ask for every file write and command, default), **Auto-accept edits** (file writes save automatically; commands and other tools still ask) or **Full access** (no approval prompts for the session) from the Agent panel, or from the phone gateway with `/permissions supervised|edits|full`. Modes are stored per session and shown in `/status`; existing path/sandbox rules still apply and Full access warns clearly.
- **Project actions in `elucid.json`:** check a file into the project root with up to 50 named shell actions (`name`, `command`, optional `id`, `icon`, `previewUrl`) and an optional `defaultPermissionMode` inherited by new sessions. The Agent panel shows an **Actions** row with one-click run, 120-second timeout (killing the process group on timeout), bounded stdout/stderr, exit code, duration and an **Open preview** button. Invalid config is reported explicitly instead of being ignored.
- **Docs and tests:** `docs/project-actions.md` documents the schema, permission table, security notes and credits; live integration tests cover config parsing/running, inherited default mode, auto-accepted writes without approval, supervised denial leaving files intact, full-access command execution without prompts and messaging `/permissions`; UI tests cover the permission selector and actions bar.

## [0.9.0] - 2027-01-02

### Added
- **Local uncensored model picker and recommendation:** Models & AI now includes a **Local uncensored models** card with eight current uncensored GGUF families — Qwen4 35B-A3B, Qwen3.8 27B, Muse-Glimmer 1.5 30B, Gemma 4 26B-A4B, Gemma 4 12B, Inkling 2 Mini, DeepSeek-V4-Pro Qwen3.5 9B and 4B — and 28 quants from ~2.2 GB to ~60 GB.
- **Hardware-based recommendation:** reads CPU, RAM, GPU/VRAM (including unified memory) and free disk, then recommends the best model and quant that fits with 2 GiB memory and disk headroom; each model shows per-quant fit hints, sizes, notes and a recommended quant.
- **Verified one-click download and local runtime:** pinned Hugging Face revisions, exact file sizes and streaming SHA-256 verification, resumable-safe `.part` handling, live progress, and a managed `llama-server` runtime on loopback (auto-detected or user-configured binary path, health monitoring, log tail on failure). **Download & use** downloads, verifies, starts the server and creates/updates the **Local <model>** OpenAI-compatible provider as default; **Stop local model** stops the process and the active downloaded model restarts automatically on next launch.
- **Docs and tests:** `docs/local-models.md`, catalog/recommendation unit tests, UI tests for the recommendation/download/use/stop flow, and an ignored live integration test that downloads a real 2.3 GB model, verifies it, starts llama-server, checks the provider and completes an Elucid agent turn fully locally.

## [0.8.0] - 2027-01-02

### Added
- **Phone & messaging gateway:** new **Phone & messaging** dialog under Tools & settings (and the command palette) connects Elucid to Telegram, Discord, Slack, Matrix/Element, Mattermost, Rocket.Chat, Zulip, ntfy, IRC and a local token-protected Bridge/Webhook endpoint for WhatsApp, Signal, iMessage, LINE or custom bridges.
- **Full agent work from chat apps:** each chat is bound to a real Elucid agent session in an open project. Slash commands cover `/open`, `/new`, `/sessions`, `/resume`, `/status`, `/model`, `/mode`, `/stop`, `/approve`, `/deny`, `/reset`, `/whoami` and `/help`. Messages arriving during a turn are queued in order, typing indicators are shown where supported, and long replies are split without breaking Markdown code fences.
- **Pairing and approvals on the phone:** optional per-platform user allowlists plus one-time 8-character pairing codes (1-hour expiry, rate limited) approved or revoked in the dialog. Tool approvals keep the desktop safety flow and appear as **Approve** / **Deny** buttons on Telegram, Discord and Slack, with `/approve` and `/deny` fallbacks on every platform.
- **Photos and vision:** image attachments from Telegram, Discord, Slack, Matrix, Mattermost, Rocket.Chat, ntfy and the Bridge are downloaded, size-limited, sniffed and passed to the agent as vision images for local MiniCPM-o or cloud vision models.
- **Durable gateway state and logs:** platform settings, secrets, pairing grants and chat-to-session bindings persist in owner-only files in the Elucid data dir; the dialog shows live connection state, recent logs and pending pairings. The gateway auto-starts with Elucid when enabled.
- **Docs and tests:** `docs/messaging.md` covers every platform, commands and the Bridge HTTP protocol. Added live integration tests with fake Telegram and OpenAI-compatible servers covering round trips, slash commands, pairing, approval-button file writes, and Bridge HTTP inbound/outbox delivery.

## [0.7.0] - 2027-01-02

### Added
- **MiniCPM can see what Voice Code builds:** every Voice Code request from a vision model (enabled by default for Local MiniCPM-o 5.5 and other vision providers, toggle with **See preview**) attaches a screenshot cropped to the live preview iframe, or the exact PNG studio render when the 3D tab is showing a Form model. The attached image is shown in the transcript, and the Voice Code prompt tells the model it is seeing the current preview.
- **Preview vision helpers:** `ui/src/voiceCode/vision.ts` maps the iframe rectangle and the current monitor/window geometry onto the screenshot (including downscaled captures) and detects vision-capable providers, with unit tests.

## [0.6.0] - 2027-01-02

### Added
- **Voice Code Mode:** a full-window, Lovable-style builder opened from the top bar or command palette. Create a project with one click, pick a local or API coding model, and describe a website, app or 3D model by voice or text. The agent writes files while a live loopback playground refreshes beside the chat. Includes desktop/tablet/phone viewports, **Pick element** in the preview to reference a UI element in the next voice request, console-error capture with **Ask Elucid to fix**, automatically approved file writes inside the generated project (commands still ask), speech output and spoken yes/no approvals, a files browser, and **Timeline** snapshots taken before every change with one-click restore.
- **Elucid Form 3D engine:** a pure-Rust polyhedral modeling kernel and pipe-language evaluator integrated into Elucid (`crates/form-core`, `crates/form-lang`). The Voice Code **3D** tab renders `model.form` live in quad/iso/front/back/left/right/top views and shaded/wire/section/scale styles, shows watertight/lint checks, part stats and warnings, provides an SVG technical blueprint and an editable script with **Save & render**, and exports GLB, GLTF, STL, OBJ, 3MF, STEP, SVG and PNG to `exports/`. Scripts cannot read local files from the model.
- **Voice Code agent profile:** `agent_send_voice_code` appends Voice Code instructions and the Form language reference to a normal Build turn; `voice_code_new_project` creates projects under `~/Elucid Projects`; preview, snapshot, file and Form commands are exposed to the UI.

## [0.5.0] - 2027-01-02

### Added
- **Voice coding delegation:** pick a local or API model under **Voice setup → Coding tasks**. When you ask for code in an open project, the voice model can call `delegate_coding`; the coding model reads and edits project files and runs commands through the normal approval flow (remote providers also ask before the task is sent), then returns a short summary that voice mode speaks.
- **MiniCPM-o 5.5 Uncensored quants:** the local omni model now comes from `AtomicChat/MiniCPM-o-5_5-Uncensored-GGUF` with six standard quants (AD Q5_K_M, Q4_K_M default, AD IQ3_S, GSQ-RCO IQ3_S, AD IQ2_M, GSQ-RCO IQ2_M), pinned sizes and SHA-256. Voice, vision, TTS and Token2Wav files are shared between quants and reused; the bridge launches the selected quant file.
- **Hardware recommendation:** the Models & AI card reads CPU, RAM, GPU/VRAM (including unified memory on AMD APUs and Apple Silicon) and free disk space, recommends the quant that fits, and lets you choose another quant with sizes and notes.
- **More AI providers:** presets for DeepSeek, Moonshot Kimi, MiniMax, Alibaba Qwen (DashScope), Zhipu GLM, ByteDance Doubao (Ark), Baidu ERNIE (Qianfan), 01.AI Yi, SiliconFlow, Tencent Hunyuan, iFlytek Spark, xAI (Grok), Mistral, Groq, Together AI and Perplexity.

### Changed
- A missing quant file is shown as "Not downloaded" (with a download button) instead of a failed model error, and changing the quant requires the local voice engine to be stopped.
- The Models & AI description and README list the new providers and the uncensored quants.

## [0.4.2] - 2027-01-02

### Fixed
- **AppImage tools:** programs started by Elucid inside the Linux AppImage (screen OCR, terminals, Git, test runners, language servers, Python, opening a browser or folder) no longer inherit the AppImage's `LD_LIBRARY_PATH`/`PATH`/Python/GTK variables. System programs such as `tesseract` failed to load the bundled libraries and screen reading returned no text; it now works, and an OCR failure is reported instead of looking like a blank screen.
- **Voice mode echo:** when a reply starts playing while somebody is already talking, the recognizer's transcript no longer contains the reply's own words; the echoed stretch is removed and the reply is stopped, so the agent hears only what the person said.
- **Models & AI:** opening the dialog no longer fails its status request with a runtime panic ("Cannot drop a runtime in a context where blocking is not allowed") just because a local voice engine check was made from an async command. An installed MiniCPM-o model now shows **Ready** instead of "Not downloaded", and a model card that is still loading or unavailable no longer offers a 22 GB download.
- **Closing the window:** Elucid now always exits and stops the running session; previously the shutdown task could panic on the same blocking voice-engine check and leave an invisible Elucid process behind.
- **Session daemon after an update:** a daemon left from an older version or an earlier AppImage mount is stopped and replaced on the next start, so terminals and tools use the current binary and environment. The daemon now reports its executable and app version, and answers a `shutdown` request.
- **Voice commands:** "opening …" is understood like "open …", so a recognizer result such as "Opening YouTube" still opens the site.
- **Bottom panel tabs:** labels such as "Test Results" stay on one line instead of wrapping and making the tab bar uneven.

## [0.4.1] - 2027-01-02

### Fixed
- **Local voice engine in the Linux AppImage:** the bundled bridge no longer inherits the AppImage runtime's `PYTHONHOME` and `PYTHONPATH`, which pointed at a mount without a Python standard library, so the local MiniCPM-o voice engine starts instead of exiting with status 1. The desktop app also removes those variables when it launches the session daemon, so terminal and Python commands started from the app work normally.

## [0.4.0] - 2027-01-01

### Changed
- **Computer-use names:** leftover product labels in the computer-use panel, errors, MCP tools, comments and changelog now say Elucid. The computer-use feature is unchanged.
- **Voice turn-taking:** short openers wait a little longer, “wait”, “hold on”, “vänta” and “scratch that” stop the reply and the running turn, and “after that” or “actually” can queue or replace the next request.

### Added
- **Stories for other agents:** Claude Code, Cursor, or another local agent can read this project's recorded Stories. Access is off until the project turns it on. The listener stays on this computer, is read-only, and requires the project key. Secrets and captured values are masked or withheld, the same way Elucid's own agent reads Stories. Turn it on from **Other agents** in the Story pane, then use the shown MCP configuration or `elucid stories list`.
- **Parallel agent sessions:** a session that starts while another turn is running gets its own Git worktree, branch, reserved port and approvals. Changes stay in that copy until they are applied, and apply refuses a file the project changed after the copy was made.
- **Node.js and TypeScript debugger:** the editor can debug the current JavaScript or TypeScript file with breakpoints, continue, pause, step and stop. The pinned js-debug adapter is installed on request and listens only on this computer.
- **Mermaid diagrams in Markdown preview:** Mermaid code blocks are drawn as diagrams in the active theme. Invalid diagrams show the error and the source.
- **Allow in this session:** an eligible agent command can be allowed for the rest of that session. Destructive commands, `git push`, network tools and shells still ask every time.
- **Automatic Node.js tracing:** launching a Node.js app records HTTP and database steps in the Story without project changes. The pinned OpenTelemetry packages ship with Elucid (`scripts/prepare-node-agent.sh`). Tracing can be turned off per project, a tracing failure still starts the app, and package-manager processes such as `npm` are not instrumented.
- **Automatic Python tracing:** launching a Python app records HTTP and database steps in the Story without project changes. The pinned OpenTelemetry packages ship with Elucid (`scripts/prepare-python-agent.sh`) and stay outside the project's virtualenv. The bootstrap restores `PYTHONPATH` before application code runs, so child processes do not inherit the agent. Tracing can be turned off per project, and a tracing failure still starts the app.
- **Story checks:** a warning when the same masked database query runs five or more times in one Story, with a link to the source line and Hide/Show per project; **Compare** two Stories side by side for new errors, missing steps, query counts and timing (a time change is marked only when it is at least 100 ms and 50%). Everything stays on this computer.
- **Stage and commit in the Git view.** Turn on staging and commits per project, then stage or unstage whole files or single hunks, write a message and commit from the Git sidebar. Staged and unstaged changes are listed separately, conflicts and unfinished merges block committing, a missing Git name or email can be entered for one commit, and a commit is refused when the index or branch changed outside the view. Elucid runs only fixed Git commands for this, never pushes, never runs Git hooks (the view lists the hooks it skipped), does not sign commits, and the agent cannot stage or commit.
- **External MCP servers for the coding agent:** add a local program or a remote HTTPS server, test it, read every tool description, approve the server, and turn it on. No server is configured by default. Secrets stay in the system keyring. Every tool call waits for approval, and a changed description hides the tools until the server is approved again.
- **Token usage in the Agent panel:** how full the model context is after the latest request and how many tokens the session has used, from the numbers OpenAI-compatible, Anthropic and Gemini providers report. Estimates are marked, missing numbers show as not known, and sessions from earlier versions still open.
- **API checks, collection runs and imports.** Saved requests can expect a status, header, body field or response time. Run a whole collection and see which requests passed. Import a cURL command or a Postman collection (v2.0/v2.1); Postman scripts are never run and credentials move to the OS keychain.
- **Create test from Story.** A Story can be drafted as a Playwright browser test or an API test (Playwright, Vitest, Jest, `node:test`, or pytest). The draft is shown as a diff before anything is written, existing files are never overwritten, unrecorded inputs stay as placeholders, and confidential values are read from environment variables.
- **The agent can read Stories and run logs:** read-only tools `list_stories`, `read_story` and `read_run_logs` work in Ask, Plan and Build mode. Secrets, personal data and SQL literals are masked, captured values are withheld, and recorded text is framed as untrusted data. The Story pane offers **Send to agent** and **Send step to agent**, which add a masked preview to the next agent message; nothing is sent until you send the message, and the chat keeps the text that was sent and names the provider that received each read.
- **Inline code suggestions from a local model (off by default):** turn on *Inline code suggestions from a local model* in Editor settings. After a short pause in typing, a suggestion from a local Ollama, llama.cpp or other OpenAI-compatible server on this computer appears as ghost text; Tab accepts it, typing on keeps or dismisses it, and Escape hides it. Code is never sent to a remote provider or from files that may hold secrets (such as `.env` or key files), and the editor explains when no suitable local model is available.

### Fixed
- **Voice mode:** a spoken yes is heard once the approval question has been read; a reply that fails no longer leaves the conversation "speaking"; "repeat" repeats the last answer; a microphone that is not back yet is tried again; a typed command while paused leaves listening paused; the wake word alone is not queued while the agent works; falling asleep drops a waiting approval; what was read in the background is shown as what the user said; a question ending in "for", "that", "på" or "det" no longer waits 1.2 s; starting voice mode twice can no longer leave a microphone open; a reply cut off while its next sentence starts no longer plays that sentence; the echo of the first sentence is recognized when the next is queued before it is heard; lost speakers no longer leave the reply hanging; a microphone that gives only silence is pointed out.
- **Spoken yes or no:** a yes word inside another sentence ("go back", "is that ok") no longer approves.
- **Reading aloud:** long replies are read sentence by sentence, so a reply of several thousand characters no longer fails after 20 s; on Windows the reply is passed to the system voice without being written into a PowerShell script, the voice follows the language, and no console window opens.
- **Language:** on macOS and Windows the system language and country are read from the system, so Swedish speech is preferred on a Swedish Mac or PC.
- **Spoken web reading:** every redirect is checked like the first address, and the connection only reaches the addresses that were checked.
- **Routines and reminders:** letters that change length in lowercase ("ẞ", "İ") no longer break "when I say … do …" or "remind me to … in 50 minutes"; "every day at 9" stays at 9 when the clocks change.
- **macOS:** the app says why it uses the microphone and the camera, so macOS asks instead of ending the app.
- **Dictation:** a recording that ran a moment past one minute is kept, and samples that are not numbers are cleaned.

## [0.3.0] - 2026-12-31

### Added
- **Native Windows 10/11 support:** full cross-platform workspace (`#[cfg(unix)]`/`#[cfg(windows)]` fallbacks across `code`, `workspace`, `testing`, `launch`, `engine`), Windows native `scripts/install.ps1` (SHA-256 verified), `windows-latest` CI packaging (`.exe` NSIS + `.msi`), PowerShell shell execution, Win32 mouse/keyboard/window control (`SetCursorPos`/`mouse_event`/`SendKeys`/`SetForegroundWindow`), Windows clipboard, screenshot capture, SAPI `System.Speech` TTS, `dshow` webcam capture, and Windows volume/media keys.
- **Elucid GUI reliability:** post-action screen verification (`screen_fingerprint` + `screen_diff_percent`), `screenChanged` / `WARNING: screen did NOT change` feedback and repeat-action `[LOOP DETECTED]` notifications, `[0..999]` normalized coordinates (`normalized: true`), compound `type` with `(x, y)` + `clear` + multiline `enter`, directional `scroll` (`direction`/`amount` incl. horizontal `REL_HWHEEL`), `triple_click`, `long_press`, `hover`, `hotkey`, `wait`, and fused single-session `batch` (up to 8 steps, one approval).
- **Reliable colored HTML button clicking:** pure-Rust same-color connected-component button pill detector (`detect_and_ocr_buttons`) with parallel per-button `--psm 7` OCR using `min(R,G,B)` inversion for white-on-orange/blue/green/dark buttons, ROI-band + pass prioritization, multi-workspace `self_window_rects` scoping, and pre-click target window focus (`focus_window_at`).
- **Real-time live camera in Voice Mode:** continuous ~5 fps webcam MJPEG stream (`CameraLive`, RGB cameras before IR), pulsing LIVE preview, automatic **Live describe** in an isolated session (so room descriptions never pollute commands), and 1-tap **Describe now** / **Turn into code** / **Save notes** chips.
- **Voice & workspace polish:** Voice history drawer with Copy & Re-run + ↑/↓ recall when typing, Agent reply Copy + Markdown transcript export, Story pane **All / Errors / Pinned** filters + search, Code pane **Copy ref**, frosted-glass voice bar with status glow, `click_text`, `system_info`, instant browser/scroll/edit/audio/dictation commands, voice routines, Wayland/macOS watchers, password-manager OCR shield, and `elucid --version`.

## [0.2.2] - 2026-12-31

### Added
- **Real-time live camera vision in the Voice Mode toolbar:** toggle the **Video** button in
  the floating voice bar to start a continuous 5 fps live webcam stream (`ffmpeg` MJPEG pipe,
  RGB cameras prioritized over IR sensors, 0 ms live-frame access, automatic LED shutdown on
  exit). Includes a **Live** preview feed, automatic real-time scene narration (**Live describe**
  detects when you hold up a new diagram/sketch and describes it aloud while yielding instantly
  when you speak), 1-tap **Describe now** / **Turn into code** / **Save notes** chips, dual
  screen+camera vision, and a Camera readiness pill in Voice setup.
- **Instant zero-AI desktop commands (English & Swedish):** browser tabs (`next tab`, `previous tab`,
  `new tab`, `close tab`, `reopen tab`, `go back`, `go forward`, `refresh`), scrolling
  (`scroll down`, `scroll up`, `scroll to top`, `scroll to bottom`), editing (`undo`, `redo`,
  `copy`, `paste`, `select all`), media seek (`skip ahead`, `rewind`), audio switching
  (`switch to headphones` / `speakers`), microphone mute (`mute mic` / `unmute mic`), and
  instant direct dictation (`dictate ...` / `diktera ...`).
- **One-step `click_text` tool & `system_info` diagnostics:** click any visible button by label
  in one turn without copying raw coordinates, and inspect CPU load, RAM, disk, battery and top
  processes read-only.
- **Whole-app productivity & design polish:** 1-click **Copy** on Agent replies and Markdown
  session transcript export, **All / Errors / Pinned** and search filters in Story, **Copy ref**
  (`path:line`) in Code, **Voice history** drawer (last 10 turns with Copy & Re-run) plus ↑/↓
  history recall when typing, frosted-glass voice bar with status glow, elevated start-screen
  cards and thin scrollbars across all themes.
- `elucid --version` prints the binary version directly without opening the GUI.

### Fixed
- **Reliable real Wayland/Hyprland mouse clicks:** upgraded `/dev/uinput` to a two-device setup
  (`elucid-abs` for exact pixel placement + pure `EV_REL` `elucid-mouse` with 1 px enter nudge)
  so clicks fire reliably in GTK, browser, Electron and Qt windows.
- Excluded Elucid’s own floating bar from `screen_text` OCR matches so it never clicks its own
  transcript, and pre-validated `computer_input` arguments before requesting approval.
- Voice mode now starts **awake and listening immediately** when opened (going dormant after
  silence or “sleep”), with broader fuzzy wake-word matching (`lucid`, `alucid`, `elusive`, etc.).
- Fixed `daemon_binary` test startup race by waiting for both socket and token files.

## [0.2.1] - 2026-12-31

### Added
- **Full voice computer control** (`crates/engine/src/computer.rs`, zero `unsafe` Rust):
  `run_shell`, `read_local_file`, `write_local_file`, `list_windows`, `window_action`,
  `screen_text` (logical-coordinate OCR via `grim -s 1` + `tesseract ... tsv`),
  `computer_input` (exact `/dev/uinput` absolute pointer, layout-independent typing via
  `wl-copy` with clipboard restore, keyboard shortcuts, scroll/drag, plus `wtype`/`ydotool`/
  `xdotool`/`osascript` fallbacks), `clipboard`, `set_reminder`, `save_routine`, and
  `watch_condition` (Wayland and macOS background watcher for windows, OCR text, or PIDs).
- **Voice routines** (`crates/engine/src/routines.rs`): define instant zero-token shortcuts
  in English or Swedish (“when I say good morning, open Firefox and open YouTube”) and
  manage them in Voice setup.
- **Voice UI upgrades**: live tool-step activity in the voice bar, tool badge + monospaced
  detail preview on approval cards, single `Esc` to deny pending approvals or exit typing
  mode, 1-click Copy button on answers, response latency readout, `ResizeObserver` card
  sizing, and a live Computer control capability panel in Voice setup.
- **Privacy shield**: excludes password managers and keyrings from OCR and screen watchers.

### Fixed
- Skipped early `Step::Open` execution when Voice ID is enabled so unverified speech cannot
  open apps or URLs.
- Blocked spoken approvals while Elucid is still reading the approval prompt aloud.
- Fixed wake-word cutoff when speaking a multi-word question after the wake word.
- Fixed recurring reminders producing empty notifications and added polite EN/SV phrasing
  (“Can you remind me to stretch in 50 minutes?”, “Kan du påminna mig att ... om 15 minuter?”).
- Fixed `parse_agent_response` fence boundary handling, added `name`/`args` aliases, and
  added one automatic self-correction round on malformed `engine-tool` blocks.
- Fixed `backgroundRequest` hijacking local file/code/screen phrases as web searches and
  stopped `classifyVoiceCommand` from blocking prose containing `file:` or `data:`.
- Stripped unclosed streaming code fences in `speakableText`.
- Added macOS fallbacks for `media_key` and `CloseWindow`, and `pactl` volume readback.
- Removed the hard prompt refusal in voice mode so any spoken request reaches the agent (approvals still protect sensitive actions), exposed `write_memory`, `search_sessions` and `read_session` in voice mode, and fixed `is_unasked` dropping follow-up confirmations like “yes” or “go ahead”.
- Wired `pin_action` into StoryPane (`Pin` / `Pinned` button) and stabilized the `testing::a_watch_rerun_waits_for_a_busy_report_path_and_then_runs` watch test.
- Switched to the Elucid Source-Available License (free personal use and contributions; no selling or redistribution without permission) and simplified `CODE_OF_CONDUCT.md`.

## [0.2.0] - 2026-12-31

### Added
- **Wake word** (default “Elucid”, 1 to 60 minutes or always listening): says “sleep” to
  end the session; works in English and Swedish and with a wake word of your choice.
- **Voice ID** (optional): a 26 MB WeSpeaker ResNet34 model on this computer
  (`onnx-community/wespeaker-voxceleb-resnet34-LM`, CC-BY-4.0, SHA-256 pinned) learns
  your voice from three sentences and stores only a 512-number fingerprint; commands,
  questions and spoken approvals must then sound like you.
- **Scheduled commands and reminders** in English and Swedish: “in 20 minutes, remind
  me to stretch”, “at 15:30 open the calendar”, “every weekday at 9, open YouTube”;
  a list in Voice setup, desktop notifications when they fire and spoken when voice
  mode is open.
- **Background reading**: “in the background, read example.com and tell me what it
  says” or “search the web for …” reads a page through Obscura (or directly) while the
  conversation keeps listening, then answers from it.
- **“What can I say?”** gives examples aloud.
- **Voice mode without a project**: questions, the computer and the web work from
  the start screen. Project files stay out of reach until a project is open.
- **Fast voice**: replies are read by Piper (Linux, Swedish and English, pinned
  SHA-256 downloads) or the system voices (macOS), sentence by sentence while the
  answer is written. A sentence takes 30 to 100 ms instead of five seconds.
- **Instant voice commands** in English and Swedish that need no model: apps,
  sites, folders, web searches, volume, media keys, brightness, workspaces,
  screenshots, time and date. The first thing a sentence asks to open is opened
  while it is still being said.
- **Talking over a reply** stops it. An echo canceller takes the reply out of the
  microphone first.
- **`elucid --voice`** starts in voice mode; in a running Elucid it turns voice
  mode on and off, so that it can be bound to a key. A second start hands over to
  the running window instead of failing.
- Live transcript, a card for questions and answers, and typing in the voice bar.

- **`elucid` command line and curl installer**: `scripts/install.sh` downloads the
  latest release, verifies `SHA256SUMS`, installs the Linux AppImage payload or
  the macOS `.app` bundle and adds an `elucid` launcher with `elucid update`,
  `--version`, `--help` and `uninstall`.
- **Plugins & remote hosts dialog** (Tools menu and command palette): register
  a `plugin.json` manifest, trust selected capabilities, enable/disable/revoke,
  run plugin commands (also listed in the command palette), and pin/check/
  connect/revoke SSH hosts. Plugin registrations and host pins are persisted
  in the session daemon data directory so they survive restarts, and pinned
  hosts are listed with check/connect/revoke actions.
- **Restorable terminal history**: with "Remember terminal history" enabled,
  terminal output is snapshotted while idle and on close, bounded per tab and
  project with 7-day expiry, and offered as a read-only dormant view (search,
  copy, start a fresh shell) on the next visit.
- **Git gutter marks** in the editor for added/changed/deleted lines of clean
  saved files (read-only, only when the project is Git-trusted).
- **Editor context in the status bar** (file name, cursor line, unsaved count)
  and a simpler API sidebar empty state.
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
- **Open project from the command line**: `elucid /path/to/project` (or
  `--project <dir>`), plus macOS "Open with" folder events while running.
- **Recent projects** on the start screen (one click to reopen, removable).
- New command-palette entries: Models & AI, Open voice mode, Voice setup.
- **macOS support** for screen capture (`screencapture`), opening links/paths
  (`open`) and `llama-omni-server` lookup; macOS guide in `docs/macos.md`.
- Open-source project files: MIT `LICENSE`, `CONTRIBUTING.md`,
  `CODE_OF_CONDUCT.md`, `SECURITY.md`, issue/PR templates and a release
  workflow.

### Changed
- Voice mode listens in the engine instead of polling from the interface: the
  microphone stays open between sentences, recognizers stay in memory, and the
  recognizer's end-of-turn head replaces a fixed pause of 1.3 s.
- Voice turns use a prompt of about 1,200 characters and the last eight turns.
- The screen is captured only for questions about it, as a smaller JPEG.
- An open, idle workspace is no longer drawn again twice a second: about 0.5 %
  of a processor instead of 3.6 %.
- The terminal, Markdown and large dialogs load when they are used: the start
  bundle is 1.0 MB instead of 1.6 MB.
- Release builds use thin LTO and are stripped.

### Fixed
- Consent for remote APIs given in Voice setup reaches the voice bar.
- An interrupted answer frees the local model at once; it used to refuse new
  questions for up to a minute.
- A local engine left running by an earlier Elucid is recognized as running.
- The voice bar opens on the screen the window is on, not always the first one.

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
- **Confirmation dialogs work in the desktop shell.** All guarded actions
  (closing a live terminal, the unsaved-changes window-close guard, project
  switches, API request/secret/history deletes, launch and Skills & memory
  guards) go through one `confirmAction` helper that uses the native message
  dialog inside Tauri and falls back to `window.confirm` elsewhere; plain
  `window.confirm` is ignored in WebKitGTK/WKWebView and silently cancelled
  those prompts.
- Terminal history is stripped of ANSI/control sequences before display, and
  the terminal empty/dormant view scrolls and stays inside the bottom panel
  instead of overflowing over the editor.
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
