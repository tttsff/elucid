# Phase 5 non-Git safety and licence spikes — 2026-12-27

These are disposable research checks, not approval to add runtime dependencies.
The temporary npm project is `/home/elam/tmp/elucid-phase5-spikes`; the app
lockfile was not changed. Install log:
`/home/elam/tmp/elucid-phase5-spike-install.log`.

## Terminal serialization

- Installed and tested `@xterm/xterm` **6.0.0** and
  `@xterm/addon-serialize` **0.14.0**, both **MIT**.
- An asynchronous `terminal.write` followed by `SerializeAddon.serialize()`
  returned a non-empty string (16 bytes in the smoke fixture); slicing the
  result to a bounded length also worked.
- The addon calls itself experimental. Phase 5 may use it only for explicit,
  opted-in dormant history, with bounded capture/truncation, no raw-ring
  restore and no automatic PTY or command replay. A raw-ring restore remains
  rejected.

## Markdown and diff/hash candidates

- Installed and server-rendered `react-markdown` **10.1.0** and `remark-gfm`
  **4.0.1**, both **MIT**. A fixture containing `<script>alert(1)</script>` did
  not produce a raw `<script>` element. Phase 5 must keep raw HTML omitted or
  escaped, render React elements only and never use `dangerouslySetInnerHTML`.
- The npm `similar` candidate is **0.1.0**, MIT; it is not selected. The Rust
  `similar` and `sha2` crates already in the workspace lockfile remain the
  diff/hash candidates and need the normal licence/SBOM review before any new
  direct use. `sha2` is present in the lockfile at 0.11.3 (with an older
  transitive 0.10.9 entry).

## Images, links and privacy

- No image parser is selected yet. PNG/JPEG/GIF/WebP/BMP/ICO/TIFF candidates
  need magic-byte, MIME, dimension, animation-frame and decode-budget tests.
  **AVIF/HEIC is excluded from the initial phase-5 scope** unless a later
  explicit decision adds a reviewed parser and tests.
- External links remain explicit-click, http/https-only, with credential,
  control-character and length checks plus confirmation for untrusted links.
  No automatic navigation or network fetch is part of these spikes.
- `engine-secrets` retains its 64 MiB fail-closed scan boundary: `scan_text`
  returns value-free findings and `redact_text` returns the value-bearing
  redacted copy. Raw attachment content is provider-bound for the live turn;
  persisted attachment context is redacted. Raw checkpoints remain off until
  explicit opt-in.

## Handoff and dependency decisions

- Snapshot v1 fields and the phase-4 single-owner UI state, raw saved hash,
  apply-hold and context-menu contracts are covered by the Task 1/2/3 tests.
- Phase 3's `AgentContextItem`, preview API, secret APIs and composer extension
  host are present. Phase 5 still needs to register its attachment module and
  settle the phase-6 whole-snapshot/history/trust/preference handoff.
- No xterm-serialize, Markdown renderer, image parser or other new runtime
  dependency is approved by this document. Any selection requires an exact
  version, lockfile update, licence/notices/SBOM review and compatibility
  evidence before implementation.
