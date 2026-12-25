# Phase 3 skills and memory — verification evidence

Date: 2026-12-25  
Baseline: `0b9d82a` (`test: assert no bundled skill content`)  
Scope: Task 13 hardening, security review and live-check evidence. Logs and screenshots are outside the repository under `/home/elam/tmp/`.

## Automated gates

| Gate | Result | Evidence |
| --- | --- | --- |
| `cargo test --workspace` | **PASS** — 105 test binaries/suites, **1,221 passed, 0 failed** | `/home/elam/tmp/phase3-workspace-tests.log` |
| `cargo clippy --workspace --all-targets -- -D warnings` | **PASS** | `/home/elam/tmp/phase3-workspace-clippy.log` |
| `cargo build -p engine-desktop` | **PASS** | `/home/elam/tmp/phase3-desktop-build.log` |
| `npm --prefix ui test -- --run` | **PASS** — 66 test files, **786 passed** | UI Vitest output |
| `npm --prefix ui run build` | **PASS** — TypeScript and Vite | UI build output |
| `npm --prefix ui run lint` | **PASS with 0 errors** — four pre-existing warnings in unrelated files | UI lint output |
| `cargo fmt --all -- --check` | **PASS** | formatting check |
| `git diff --check` | **PASS** | diff check |
| Lockfile/dependency diff | **No `Cargo.toml`/`Cargo.lock` changes** from `b52e4e5` through `0b9d82a` | `git diff --stat b52e4e5..HEAD -- Cargo.toml Cargo.lock` |
| `cargo deny check` | **NOT RUN — tool unavailable** | `error: no such command: deny`; no `cargo-deny` executable is installed. This is not counted as a pass. |

Focused suites also passed during Task 8–12 implementation: agent 58, Engine lib 116, engine agent-data 64, engine skills 71, engine-store agent-data 31, and desktop 24. These are included in, not additional to, the workspace total above.

## Isolated real-window smoke checks

The current debug desktop binary was built and launched on an isolated X11 display (`:98`) with fresh data under `/home/elam/tmp/phase3-live-host/` and a disposable project. The running executable inode was checked against the newly built binary.

Verified in the real window:

- The application starts and opens the disposable project through the main project-path field.
- The command palette contains `Open skills & memory` (`skills.memory.open`).
- The Skills & memory dialog opens and shows the skills manager, master-exposure explanation, egress/read-barrier/project-binding warnings, and Memory/History tabs.
- The New SKILL.md form opens and saves a user skill; reload-from-disk reports success.
- A separate backend probe on a copy of the same data directory finds `my-skill` as a `UserNative` candidate in `Disabled` state, confirming file discovery independently of the GUI.

Screenshots and logs are in `/home/elam/tmp/phase3-*.png` and `/home/elam/tmp/phase3-*.log`.

## Not completed / limitations

- The complete real-window matrix from Task 13 Step 3 was **not** executed. Native GTK folder-picker focus, duplicate dialog windows, and unavailable AT-SPI made reliable end-to-end automation of import/export token flows, master-off behavior, memory/recall/wipe flows, and phase 2A/2B regressions impractical in this session. They are covered by the automated suites where available, but are not claimed as live-check passes.
- `cargo deny check` remains outstanding until `cargo-deny` is installed or supplied by the environment.
- A separate independent whole-branch reviewer was not available through this harness. A direct self-review of the Task 8–12 diff found no new Critical/Important finding; this is not represented as an independent review sign-off.
- Task 14 packaging should therefore wait for the remaining live checks, dependency audit, and independent review rather than treating this document as full Task 13 acceptance.

## Disposition

No new Critical or Important code finding was identified in the direct review. Task 8's review findings were addressed in `c5670b8`; Tasks 9–12 are committed and their focused gates pass. The outstanding items are evidence/tooling gaps, not silently accepted test failures.
