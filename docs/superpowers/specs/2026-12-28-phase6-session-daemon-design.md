# Phase 6 — session daemon design

Date: 2026-12-28. Status: first implementation slice approved for execution on
`build/engine-0.1`; the full phase remains open until terminals, run sessions,
reconnect and security acceptance are delivered.

## Decisions for the first slice

- The daemon is local-only. It uses a single-instance lock in the Engine data
  directory and an owner-only Unix socket; there is no network listener and no
  remote pairing in this phase.
- Terminals move first. Run sessions and agent turns remain in the current
  Engine until their ownership and evidence boundaries are migrated.
- The daemon owns persistent terminal processes. The SQLite store and evidence
  pipeline remain single-writer during this slice; no second writer is introduced.
- IPC is newline-delimited JSON with a random token in a mode-0600 token file,
  a mode-0600 socket, and Linux `SO_PEERCRED` UID verification. Wrong tokens and
  wrong-UID peers are rejected without executing a command.
- Automatic at-login startup is opt-in and is not implemented in this slice.
- The existing in-process terminal client remains compatible while the daemon
  transport is introduced; no UI behavior is changed by this slice.

## Remaining phase gates

1. Lock, socket, token and peer authentication tests.
2. Move `TerminalManager` ownership to the daemon and preserve open/write/resize/
   close and output events across client disconnects.
3. Reconnect and restore terminal tabs, cwd and bounded scrollback without
   duplicating processes.
4. Migrate run sessions/preview with one Store/evidence writer.
5. Lifecycle, cleanup, IPC permission, cross-window and security review.
6. Full Rust/UI gates, real-window checks, SBOM/notices and package evidence.

Phase 7 (plugin SDK), phase 8 (NOCA), phase 9 (final hardening/package) and the
user-deferred phase 10 (remote access) remain separate workstreams.
