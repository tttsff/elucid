# Phase 6 implementation plan — session daemon

Baseline: `dcc810f` plus the first daemon authentication slice. The approved
order is terminals first, then run sessions/preview, then agent work where
feasible. The current in-process Engine remains the compatibility path.

## P6-1 — local daemon core (implemented)

- [x] Single-instance lock file per Engine data directory.
- [x] Owner-only Unix socket and token file (mode 0600).
- [x] Linux `SO_PEERCRED` UID check plus token authentication.
- [x] Ping request/response and wrong-token regression tests.
- [x] Standalone `engine-daemon` binary with safe SIGINT/SIGTERM shutdown.
- [x] Single-instance and clean-restart tests.

## P6-2 — persistent terminals

- [x] Make the terminal manager daemon-owned and expose open/write/resize/close
  over authenticated daemon IPC; the existing `TerminalClient` contract remains
  the compatibility path.
- [x] Preserve open/write/resize/close and output/exit events with bounded
  buffering, live subscription and reconnect without duplicate shells.
- [ ] Restore terminal tabs, cwd, titles and bounded scrollback without starting
  duplicate shells.
- [ ] Add lifecycle, background-process cleanup and disconnect/reconnect tests.

## P6-3 — run sessions and evidence ownership

- [x] Daemon-owned `SupervisedSession` start, snapshots and stop with process
  cleanup tests; gateway, Store and evidence ownership remain unchanged.

- [x] Expose supervised run session start, snapshots, logs, restart and stop
  over authenticated daemon IPC and route Engine session start/stop through
  `DaemonClient` when configured. Engine retains the single gateway/Store/
  evidence writer; the daemon owns the supervised processes.
- [ ] Keep exactly one SQLite/evidence writer and preserve continuous evidence.
- [ ] Test crash/restart, stale-process cleanup and window-close recovery.

## P6-4 — reconnect and security acceptance

- [ ] Authenticated local IPC permission tests and wrong-peer tests.
- [ ] Explicit daemon shutdown/restart and owned-process-tree cleanup.
- [x] Cross-client shared terminal state and reconnect checks; optional at-login startup remains a separate decision.
- [ ] Full Rust/UI/typecheck/lint gates, real-window verification, SBOM/notices,
  release notes and package/clean-install evidence.

Phase 7 plugin SDK, phase 8 NOCA, phase 9 final hardening/package and the
user-deferred phase 10 remote access remain separate gates.
