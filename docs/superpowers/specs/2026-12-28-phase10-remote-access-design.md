# Phase 10 — remote access over SSH

Date: 2026-12-28. Status: deferred workstream specification for final program
completion; no public listener or cloud relay is introduced implicitly.

## Architecture

Remote Engine clients pair with the phase-6 session daemon over the user's SSH
connection. The daemon's authenticated local IPC is tunneled through SSH; there
is no new public TCP listener, cloud relay or automatic network exposure.

## Security and lifecycle

- Pairing is explicit and revocable. Host keys are pinned and verified before
  the first connection and on subsequent connections.
- SSH credentials stay outside plugin sandboxes and task traces. Remote clients
  receive only the capabilities explicitly granted to that client.
- Remote access does not change NOCA target connectivity or the local daemon's
  owner-only Unix socket. Native iPhone/Android clients and a Stencil-style
  relay are separate later decisions.
- Disconnect, revoke, host-key mismatch and daemon shutdown must clean up
  sessions without duplicating or silently killing unrelated processes.

## First slice

1. Pairing configuration, host-key pin verification and revocation tests with a
   mock SSH transport.
2. Authenticated remote client/catalog commands over the phase-6 IPC boundary.
3. Cross-host live pairing test when an SSH target is available, security review
   and package evidence.

Native mobile clients, relay infrastructure and public cloud hosting remain
outside this phase.
