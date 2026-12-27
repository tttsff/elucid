# Phase 6 terminal capability spike — 2026-12-27

Baseline: `370eb27` on `build/engine-0.1`. Scratch:
`/home/elam/tmp/elucid-phase6-spike`. This is a capability spike, not a
phase-6 implementation or a claim that C2 is closed.

## Decision

Full alternate-screen fidelity is required. The user delegated the P6-3
choice and the controller selected **full alt-fidelity via a renderer
patch**, rather than accepting `inactive-screen-unavailable` when normal is
active. Stock xterm 6.0.0 cannot provide that state through its public
buffer API because `BufferSet.activateNormalBuffer()` clears the alternate
buffer. A renderer/internal-state extension is therefore a required phase-6
work item, not an accepted degradation.

## Passing capability probes

| Gate | Evidence | Result |
| --- | --- | --- |
| Build/licence | Official Zig 0.17.1 and libghostty-vt 1.1.0 SHA-256 checks; local ReleaseFast build | PASS; full product SBOM/notice review remains |
| Both screens | Snapshot encode/decode preserves primary and alternate content in both active-screen cases | PASS for content; independent cursors need the patch below |
| Query ownership | xterm parser handlers suppress DA1/DA2/DSR/DECRQM/DECRQSS and OSC 4/10/11 automatic replies; XTVERSION stays silent; keyboard and color settings work | PASS |
| Resize | Effective dimensions survive 132x40, 40x10, 80x24, 20x5, 500x200, same-size and snapshot; zero resize is rejected without change | PASS for the model probe |
| Representation | Read-only Ghostty screen formatter plus patched xterm preserves both buffers, independent cursors, active screen and public modes in both active-screen cases | PASS for the fixture |
| Forbidden sequences | Canonical fixtures contain only allowed palette OSC 4 settings and structural/style sequences; no metadata, hyperlink, clipboard, DCS/APC or query sequences | PASS for the fixtures |
| Alacritty fallback model | Official `alacritty_terminal` 0.26.0 crate SHA-256 `bda177466b9524d59f1b12f0dd30b68696788e9992a7e959021c4a0ed96fcf59`; research-only read-only `inactive_grid` accessor; both active-screen cases, independent cursors, and resize through 500x200 | PASS for extraction/resize only; full fallback gate remains |

The full Ghostty model round-trip is in
`phase6-terminal-spike/results/canonical_full.log`. The patched-xterm
round-trip is in `phase6-terminal-spike/results/full-results.json`.

## Required design changes

1. **Ghostty read-only screen selection.** The stock public formatter is
   active-screen-only. The scratch patch adds
   `ghostty_formatter_terminal_screen_new`; it rejects uninitialized screens
   and does not mutate active-screen or cursor state. An upstream/FFI/ABI
   decision, licence review, SBOM/notices and regression tests are still
   required before product use.
2. **Renderer state preservation.** Stock xterm clears alt on normal
   activation and copies cursors on transitions. The scratch patch preserves
   independent buffers/cursors. A product implementation needs a reviewed
   renderer extension or an equivalent internal-state restore API, with
   memory, resize, mode and WebKitGTK tests. It is not a claim that stock
   xterm passes.
3. **Canonical serializer is still minimal.** The passing fixture covers
   text, SGR, palette/tabstops, both screens and independent cursors. It does
   not prove the complete `terminal-contract-v1` grammar, all modes,
   Unicode/graphemes, scrollback, continuation, images, links or malformed
   input.

4. **Alacritty fallback needs the same product decision.** The scratch
   `alacritty-inactive-grid.patch` adds only a read-only `inactive_grid`
   accessor. Stock 0.26.0 keeps that grid private and `swap_alt` mutates/swaps
   state. The probe does not provide a canonical serializer, fresh-model or
   fresh-xterm round-trip, metadata/query handling, fuzzing, or worst-case
   memory evidence; those remain required before fallback approval.

## Alacritty fallback probe (limited scope)

The scratch probe at
`phase6-terminal-spike/probes/alacritty_fallback.rs` feeds a deterministic
20x5 fixture through `alacritty_terminal` 0.26.0. With the research-only
read-only accessor it verifies populated primary and alternate screens and
distinct cursors in both active-screen cases. It also checks effective
dimensions and screen retention through 132x40, 40x10, 80x24, 20x5, 500x200
and back to 80x24. The log is
`phase6-terminal-spike/results/alacritty-fallback.log`.

This is not a full S-C2 fallback pass: the fixture does not exercise a fresh
model/xterm canonical-VT round-trip, scrollback, continuation, metadata,
queries, images, malformed input, fuzzing, or memory caps. Zero-size rejection
is a daemon-boundary requirement and is not asserted by this model probe.
The patch and probe are research artifacts only; no product source or package
was changed.

## Remaining S-C2/C2 work

- Complete T01–T15, including worst-case 500x200/5,000-row memory and
  snapshot caps, split UTF-8/continuation, slow clients, sequence resume,
  two viewports and exited-while-detached behavior.
- Add reproducible fuzz targets, seeds, sanitizer, budget and crash policy.
- Run WebKitGTK/Tauri replay checks; Chromium is only the probe oracle.
- Complete the alacritty fallback against the same gates. The current
  scratch probe proves only both-screen extraction with a research patch and
  model resize; it is not a full fallback pass.
- Freeze the phase-5 restore-provider contract and terminal id/generation
  mapping; no automatic shell restart or dormant/live resurrection.
- Complete phase-6 daemon IPC, single-writer Store/evidence design,
  packaging, security review and full acceptance. No daemon was started and
  no product source or package was changed by this spike.

See `phase6-terminal-spike/README.md` for the research artifacts and patch
reproduction instructions.
