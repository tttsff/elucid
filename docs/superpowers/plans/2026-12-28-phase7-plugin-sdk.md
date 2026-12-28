# Phase 7 implementation plan — plugin SDK

Baseline: phase 6 daemon and existing command/registry infrastructure.

- [x] P7-1: JSON manifest schema, validation and limits with Rust tests.
- [x] P7-2: install/trust/enable/revoke registry and capability grants with tests.
- [x] P7-3: daemon catalog IPC, shared `DaemonContext` and Tauri catalog/execution commands.
- [x] P7-4: TypeScript window host for commands, keybindings, status, custom
  views and terminal/test/editor hooks with capability tests.
- [x] P7-5: live example plugin and wrong-capability/security tests; full Rust/UI
  gates, SBOM/notices and package evidence.

Phase 8 NOCA and phase 9 final hardening/package follow. Phase 10 remote access
remains separately specified and deferred.
