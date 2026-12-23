# Controller ruling — Cargo file-scope fallback/UI feedback (2B, 2026-12-23)

Final scoped A and C reviews rejected 6f6015d because the Cargo owning-target
file-scope fallback was selected too broadly and the UI feedback/palette could
contradict it. Ruling for v0.1.0 / 2B: take option (b) from final review C.

## Normative clarification (supersedes the UI-12/§3.7 reading for capable providers)

- The UI can determine whether a file has located runnable targets, but it
  cannot determine file→target ownership for an arbitrary Cargo file without
  provider planning. No new per-file provider resolution/preview API is added
  in 2B.
- Fallback-capable roots are included only when no located runnable file
  target matches (globally or for that provider/root). Overlapping roots must
  not add fallback roots when located targets already exist.
- For a capable root with no located runnable target in the file, "Run tests in
  this file" may submit the provider's documented File-scope owning-target
  fallback. This is authoritative and may run owning targets that have no
  located per-test item.
- The menu/command palette must not say "No runnable test in this file" for a
  command that may execute the provider fallback; the label/detail must state
  the fallback.
- If the provider finds no owning target (including non-Rust/unmapped files or
  files with no matching target), its error must be visibly surfaced to the
  user even when the Tests view is not active, and the action must not silently
  retry, broaden to the whole command/root, or fabricate tests. This is an
  accepted limitation for 0.1.0; a future per-file provider
  resolution/preview API is required for pre-flight ownership checks.
- Providers without a documented fallback keep the no-located-target/no-action
  behavior. Cursor/Watch/Coverage and whole-command scopes are not broadened.
- Implementation must add tests for overlapping capable roots plus located
  targets, fallback-only files, truthful palette labels, visible provider error
  for unmapped files, and the non-capable/outside-root paths.

The accepted-decisions/addendum and final Task 10 release record must record
this clarification and the accepted limitation. The final C/A re-reviews must
verify it.
