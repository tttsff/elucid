# TerpPilot and Benson port to Elucid NOCA — 2026-12-28

Forked repositories:

- `tttsff/TerpPilot` from `OnlyTerp/TerpPilot` (Apache-2.0)
- `tttsff/benson` from `kenveroworks/benson` (MIT)

## Ported behavior

- TerpPilot-style `look`, `act`, `check`, `task` and `stop` operations with an
  external `TerpPilotRuntime` (`TERPPILOT_BIN`), explicit task approval and
  audit entries.
- Benson-inspired `SafetyGate`: credential paths, unsafe URL schemes and
  self-tampering are hard blocked; consequential actions require approval.
- Benson-inspired `ActionJournal`: reversible action snapshots and reverse
  rewind plans for tabs, typing, clipboard and app switches.
- Benson-inspired `PrivacyRedactor`: masks API tokens, credentialed URLs,
  private keys and SSNs in operation output.
- Benson-inspired MCP JSON-RPC server with `initialize`, `ping`, `tools/list`
  and `tools/call`, including act-then-observe responses.
- Daemon IPC and Tauri commands for computer use, undo, completion and MCP;
  Agent Computer Use panel exposes Look/Act/Check/Stop and Undo last.

## Verification

NOCA computer-use, control-plane, safety/journal/privacy and MCP tests pass.
Daemon, standalone daemon and desktop tests pass. Full workspace clippy passes
with warnings denied. UI controller tests and production build pass.

No NOCA, TerpPilot or Benson runtime, model, image or credential is bundled.
A live external runtime/target is still required for end-to-end desktop
acceptance; the adapter fails explicitly when it is unavailable.
