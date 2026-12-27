# Phase 6 terminal capability-spike evidence

Research-only artifacts for the 2026-12-27 S-C2 capability probes. These are
not product-ready patches and are not part of the Engine package.

- `ghostty-screen-formatter.patch`: scratch libghostty-vt 1.1.0 patch adding
  `ghostty_formatter_terminal_screen_new`, a read-only screen-selected
  formatter. It rejects uninitialized screens and does not switch screens or
  copy cursor state.
- `alacritty-inactive-grid.patch`: research-only `alacritty_terminal` 0.26.0
  patch adding a read-only `inactive_grid` accessor; it does not swap grids or
  copy cursors. The source crate SHA-256 is
  `bda177466b9524d59f1b12f0dd30b68696788e9992a7e959021c4a0ed96fcf59`.
- `probes/alacritty_fallback.rs` and
  `results/alacritty-fallback.log`: limited both-screen/independent-cursor and
  model-resize fallback probe. This is not a complete fallback approval.
- `ALACRITTY-FALLBACK-SHA256SUMS`: hashes for the new probe, patch and log.
- `patch_xterm.py`: exact-snippet patch for xterm 6.0.0 `lib/xterm.mjs`.
  It preserves independent normal/alternate cursors and retains the alternate
  buffer when normal becomes active. `fillViewportRows` still initializes only
  an empty buffer.
- `probes/`: C and browser probe sources.
- `results/`: probe logs and JSON reports.
- `fixtures/`: canonical VT byte fixtures and expected per-screen VT state.

The full report is `../2026-12-27-phase6-terminal-spike.md`.

## Alacritty probe reproduction

Use the official `alacritty_terminal-0.26.0.crate` (SHA-256 above), apply
`alacritty-inactive-grid.patch` to `src/term/mod.rs` in a scratch copy, and
compile `probes/alacritty_fallback.rs` as a small Rust binary with
`alacritty_terminal = { path = "<scratch-copy>", default-features = false }`.
The original run used Rust 1.100.1 and is recorded in the log. No product
worktree dependency or package is required.
