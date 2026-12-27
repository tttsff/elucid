# Phase 6 terminal capability-spike evidence

Research-only artifacts for the 2026-12-27 S-C2 capability probes. These are
not product-ready patches and are not part of the Engine package.

- `ghostty-screen-formatter.patch`: scratch libghostty-vt 1.1.0 patch adding
  `ghostty_formatter_terminal_screen_new`, a read-only screen-selected
  formatter. It rejects uninitialized screens and does not switch screens or
  copy cursor state.
- `patch_xterm.py`: exact-snippet patch for xterm 6.0.0 `lib/xterm.mjs`.
  It preserves independent normal/alternate cursors and retains the alternate
  buffer when normal becomes active. `fillViewportRows` still initializes only
  an empty buffer.
- `probes/`: C and browser probe sources.
- `results/`: probe logs and JSON reports.
- `fixtures/`: canonical VT byte fixtures and expected per-screen VT state.

The full report is `../2026-12-27-phase6-terminal-spike.md`.
