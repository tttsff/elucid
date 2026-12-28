# Phase 10 implementation plan — remote access

- [x] P10-1: pairing config, pinned host keys and revocation with mock SSH tests.
- [x] P10-2: authenticated remote client/catalog transport and SSH `StrictHostKeyChecking` transport over phase-6 IPC.
- [ ] P10-3: cross-host live pairing test when available, security review and
  package evidence.
- [x] P10-4: document mobile/relay boundaries and external prerequisites.

This phase follows the phase-9 local package and does not create a public
listener or cloud relay by default.
