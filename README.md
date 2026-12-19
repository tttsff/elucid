# Engine

Engine is a local-first desktop tool for seeing what actually happens when you use a project: from a UI event through the network and backend code to data, side by side with the source. The engine core is Rust. The visible interface is a TypeScript UI inside a Tauri desktop app. The longer-term design adds framework-independent code understanding, search, runtime adapters and AI explanations.

**Status: M0 is an internal walking skeleton, not the final product or the final UI.** It proves one complete path with one manual session:

- open a local project and seed a Universal Code Model (UCM)
- run one manually configured process
- load the project through a loopback preview proxy that injects a browser recorder
- receive OTLP/HTTP JSON and browser evidence
- assemble one Action from W3C trace context and build a source-linked Story
- show the Story and highlighted source in a minimal Tauri desktop UI
- open the preview in the system browser and stop the session cleanly

M0 has no framework adapters, code search, LSP, AI explanations, embedded preview, tray, automatic updates, installers or final visual design. Those are later milestones in the [design spec](docs/superpowers/specs/2026-12-19-universal-engine-design.md). Read the approved [M0 plan](docs/superpowers/plans/2026-12-19-m0-walking-skeleton.md) and the [technology review](docs/research/2026-12-19-technology-review.md) for the reasoning and tradeoffs.

## Workspace layout

```text
apps/desktop/src-tauri   Tauri 2 shell, permissions, IPC commands and shutdown handling
agents/browser           Out-of-tree browser recorder injected by the preview proxy
crates/
  code                   Project file loading and UCM seed
  domain                 IDs, Actions, Steps, Stories and source references
  engine                 Engine facade, session lifecycle and evidence pipeline
  evidence               OTLP normalization, source maps, action assembly and stories
  gateway                Loopback ingest/receiver gateway and preview proxy
  languages              Language provider support
  launch                 Process supervision and crash-safe session records
  store                  SQLite persistence
  ucm                    Universal Code Model seed, grammar support and inventory
fixtures/web-sql         Owned reference project: React UI, Node server and SQLite
ui                       React/TypeScript/shadcn UI
docs                     Design spec, plans and research
.github/workflows        Linux/macOS CI
```

The [UI README](ui/README.md) documents the frontend stack and commands. The [fixture README](fixtures/web-sql/README.md) documents the fixture's server, recorder checks and source-map layout.

## Prerequisites

- Rust with `rustup`. The repository pins **Rust 1.100.1** in `rust-toolchain.toml` and needs `rustfmt` and `clippy`.
- **Node.js 24 or newer** and npm. CI runs Node 24.
- **Playwright Chromium** for the fixture browser tests: `(cd fixtures/web-sql && npx playwright install chromium)`.
- A graphical session for the Tauri window. The automated Rust and UI tests do not need a display.

Linux also needs the Tauri 2 webview and build prerequisites. On Debian/Ubuntu:

```sh
sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
  librsvg2-dev libxdo-dev libssl-dev pkg-config patchelf
```

On Arch/CachyOS, install `webkit2gtk-4.1`, `gtk3`, `librsvg`, `pkgconf`, `patchelf` and the base development toolchain (`base-devel`). The M0 app has no tray, so no AppIndicator package is required. Check the webview with:

```sh
pkg-config --modversion webkit2gtk-4.1
```

macOS uses the system WebKit and needs the Xcode command-line tools. macOS signing and notarization are not part of M0.

## Install and build

Run these from the repository root:

```sh
npm ci --prefix ui
npm ci --prefix fixtures/web-sql
npm --prefix fixtures/web-sql run build
(cd fixtures/web-sql && npx playwright install chromium)
npm --prefix ui run build
```

The last command matters before any Cargo command that builds `engine-desktop`: the Tauri crate embeds `ui/dist` at compile time. If you edit the UI, rebuild it before rebuilding the desktop crate.

The fixture build produces `fixtures/web-sql/dist`, including the source maps used to map the browser's `fetch` call to `web/src/App.tsx`. Both `node_modules` and `dist` are ignored.

## Tests and checks

After the install/build steps:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check -p engine-desktop

npm --prefix ui test -- --run
npm --prefix ui run lint
npm --prefix fixtures/web-sql run test:e2e
```

`cargo test --workspace` includes the Rust unit tests, the desktop command tests and the fixture end-to-end test that drives a real browser click through the browser recorder, preview proxy, OTLP ingest, assembler and store. It requires the fixture to be built and Playwright Chromium to be installed. The separate fixture e2e command runs the fixture's standalone browser test.

Run the M0 UI alone with the native window:

```sh
npm --prefix ui run build
cargo run -p engine-desktop
```

The Tauri app stores its Engine data under the platform application data directory, for example `~/.local/share/dev.engine.desktop` on Linux or `~/Library/Application Support/dev.engine.desktop` on macOS.

### Manual M0 flow

1. In the Engine window, enter the absolute path to `fixtures/web-sql` and choose **Open project**. You should see the file and UCM counts.
2. Leave the program as `node`, the arguments as `server.mjs`, and choose a free port (the default is `8787`). Choose **Start**.
3. Choose **Open in browser** in the Preview pane and click **Load order** on the fixture page. Keep the page open for about a second so the recorder's 700 ms idle timer can close the Action.
4. Back in Engine, the Action and its UI, network, backend and data steps should appear. Select a step to read and highlight its source in the code pane.
5. Choose **Stop**, or close the window. Both stop the active session; crash leftovers are cleaned up on the next Engine start.

The preview is opened in the system browser in M0. There is no embedded iframe yet. The minimal dark UI frame uses native Tab/Enter focus and clickable Action/Step buttons; the full keyboard keymap and final visual design belong to M5.

## Known follow-ups from the M0 review

M0 deliberately stops short of a few requirements that belong to the full 0.1 product. They are tracked here so they do not disappear while the later milestones are built:

- The gateway binds loopback and authenticates ingestion and browser events with per-session tokens, but Host/Origin validation and deny-by-default CORS from spec §11.3 are not implemented yet. Add them with the M2/M3 gateway hardening.
- A browser `ActionEnded` that arrives before its `ActionStarted` is ignored by the M0 assembler (the recorder normally posts start roughly 700 ms before end). Out-of-order end reconciliation belongs to the evidence/agent hardening milestone.
- There is no single-instance/session-ownership lock. A second Engine process using the same data directory can treat a verified live session from the first instance as stale; session ownership moves into the M2 lifecycle work.
- Initialization failures are returned from Tauri setup with the data-directory path and cause; Tauri reports them as a startup failure, not a native error dialog. A dedicated error surface is later UI work.

## CI

`.github/workflows/ci.yml` runs a Linux/macOS matrix. It installs Node 24 and Rust, the Linux Tauri dependencies, Playwright Chromium, builds both frontend assets, and runs the same Rust, UI and fixture checks listed above. Dependency installation is the only networked setup; the tests themselves use loopback/local resources. Local M0 verification was performed on Linux. The macOS job is part of the CI matrix but was not executed in this development environment; signing and notarization remain outside M0.

## Troubleshooting

- **`pkg-config` cannot find `webkit2gtk-4.1`.** Install the Tauri Linux prerequisites above and confirm `pkg-config --modversion webkit2gtk-4.1` succeeds. This is the most common first-build failure on a fresh Linux machine.
- **`engine-desktop` has no frontend assets / `ui/dist` is missing.** Run `npm --prefix ui run build` before Cargo. Tauri embeds the asset directory; `cargo check` without it is expected to fail.
- **Playwright cannot launch Chromium.** Run `(cd fixtures/web-sql && npx playwright install chromium)`. On Linux, `npx playwright install --with-deps chromium` also installs the browser's system libraries.
- **The fixture test panics about missing source maps.** Rebuild the fixture with `npm --prefix fixtures/web-sql run build` and confirm the emitted `dist/assets/*.js.map` exists. The e2e failure message points at the fixture README and prints the Story steps; keep the path-safety checks intact and fix the fixture's source-map layout if it is wrong.
- **An Action is still `Running` after a click.** The recorder ends an Action after network activity settles and 700 ms pass with no activity. Closing the browser page before that timer fires leaves the Action running; keep the page open briefly.
- **A previous session stayed behind after a crash.** Engine removes stale session records on the next start. The session record files live under the application data directory's `sessions/` folder.
