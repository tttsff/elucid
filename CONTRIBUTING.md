# Contributing to Elucid

Thanks for helping make Elucid better! Bug reports, design feedback, docs fixes
and pull requests are all welcome.

## Reporting bugs and proposing features

- Use the GitHub issue templates (bug report / feature request).
- Include your OS (Linux distribution or macOS version), Elucid version, the
  project type (for example React + Node or Spring Boot) and exact steps.
- For UI issues, a screenshot or short screen recording helps a lot.
- Security problems: do not open a public issue; see [SECURITY.md](SECURITY.md).

## Development setup

Elucid needs **Rust 1.100.1** (`rust-toolchain.toml`), **Node.js 24+**, and the
Tauri 2 webview prerequisites:

- **Linux (Debian/Ubuntu):**
  `sudo apt-get install libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev librsvg2-dev libxdo-dev libssl-dev libasound2-dev pkg-config patchelf`
- **Linux (Arch/CachyOS):** `webkit2gtk-4.1 gtk3 librsvg pkgconf patchelf base-devel`
- **macOS:** Xcode command-line tools (`xcode-select --install`). The system
  WebKit is used, so no GTK packages are needed.

Then:

```sh
npm ci --prefix ui
npm --prefix ui run build          # Tauri embeds ui/dist at compile time
scripts/prepare-jvm-agent.sh       # bundled OpenTelemetry Java agent
scripts/prepare-node-agent.sh      # bundled OpenTelemetry Node agent
scripts/prepare-python-agent.sh    # bundled OpenTelemetry Python agent
mvn -B -q -DskipTests -f agents/jvm/pom.xml package  # bundled JVM extension (JDK 21 + Maven)
cargo build --release -p engine --bin engine-daemon  # release daemon bundled by the desktop shell
cargo run --release -p elucid      # or: cargo run --release -p elucid -- /path/to/project
```

Playwright Chromium is needed for the browser fixture tests:
`(cd fixtures/web-sql && npx playwright install chromium)`.

## Checks before a pull request

Run what CI runs (see `.github/workflows/ci.yml`):

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo check -p elucid
npm --prefix ui test -- --run
npm --prefix ui run lint
npm --prefix ui run build
```

Targeted Rust tests while developing: `cargo test -p engine --lib <name>`,
`npx vitest run src/components/<File>.test.tsx` in `ui/`.

Please add or update tests for behaviour changes: Rust unit tests next to the
module, core integration tests in `crates/engine/tests/`, UI tests next to the
component (`*.test.tsx`). Keep the existing design language (dark/light/high
contrast themes share the same tokens in `ui/src/styles.css`) and keep dialogs
accessible (focus return, labels, keyboard path).

## Lint configuration

`npm --prefix ui run lint` runs oxlint with `ui/.oxlintrc.json`. The React
Compiler advisory rules `react/set-state-in-effect`, `react/refs` and
`react/immutability` are disabled because the editor and terminal intentionally
drive state through external stores and revision counters; keep new code free of
other warnings and errors (the CI log is expected to be clean).

## Pull requests

- Keep each pull request focused and describe **what** changed and **why**.
- Link the issue it closes.
- Include screenshots for visible UI changes.
- By contributing you agree to the contribution terms in the
  [Elucid Source-Available License](LICENSE): anyone may run Elucid freely for
  personal, non-commercial use and contribute pull requests, while selling,
  redistributing or commercial use requires written permission from the
  copyright holder.
