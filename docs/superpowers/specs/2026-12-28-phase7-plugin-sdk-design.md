# Phase 7 — Tern-inspired plugin SDK design

Date: 2026-12-28. Status: feasibility decision and first implementation slice.

## Runtime decision

Use an **Engine-native TypeScript/window runtime with a daemon-hosted catalog**,
not an embedded Luau VM in the first release. The window evaluates only the
plugin's declared entry module inside the existing Tauri WebView. The daemon
owns the shared catalog and capability grants; the window never receives a
Node.js process, arbitrary shell, filesystem root or agent-approval authority.
This avoids a second runtime and native packaging dependency while preserving
a host/window split. A hybrid embedded runtime can be reconsidered if a later
plugin needs native code.

## Security and trust model

- Plugins are disabled by default. Installation, explicit trust and enablement
  are separate user actions.
- The manifest is JSON (`plugin.json`, schema 1) with a stable id, relative
  entry module, declared capabilities, commands, keybindings, custom views and
  terminal/test/editor hooks.
- Capability grants are explicit and least-privilege. A plugin cannot grant
  itself agent approval, project-path write access, network access or access
  outside its declared project/root scope.
- Commands and views use the existing command/registry and panel patterns;
  terminal hooks are observational unless a later capability explicitly allows
  input. Plugin code cannot bypass existing path guards or approvals.
- The daemon catalog is local-only and uses the phase-6 authenticated IPC.
  Remote distribution and Tern binary compatibility are not in phase 7.

## First slice

1. Manifest schema, validation and bounded size/count limits.
2. Registry states `disabled → trusted → enabled`, with explicit revoke/disable.
3. Capability registry and tests proving ungranted capabilities are refused.
4. Daemon catalog IPC and a small TypeScript window host for commands/views.
5. Live plugin example, security review, Rust/UI gates and package evidence.

Full Surface Protocol/native-pixel parity, marketplace, remote distribution,
binary compatibility with Tern plugins and native Luau execution remain outside
this phase.
