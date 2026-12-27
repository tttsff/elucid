# Phase 5 handoff contract — 2026-12-27

## Baseline and status

Phase 4 source handoff starts at `8b50612` on `build/engine-0.1`. The refreshed
package is `target/post-0.1-bundle/2026-12-27-a832b07` (code `e87590b`,
release/SBOM evidence `a832b07`). Phase 3's packaged baseline is `4269e52`.
The package includes the post-handoff fixes and passed an isolated AppImage
launch smoke check; no phase-5 product code is authorized by this record alone.

## Delivered phase-4 seams

- `EditorWorkspaceService`: open/activate/reveal, cursor/selection/scroll,
  versions/dirty state, tokenized `acquireDocumentWriteLock` /
  `releaseDocumentWriteLock`, and multi-document
  `acquireDocumentApplyHold` / `releaseDocumentApplyHold` with close/reopen
  blocking and lock-loss cleanup.
- `savedContentHash`: the raw Engine disk hash, including BOM/EOL; the editor
  buffer remains LF-normalized for dirty comparison.
- `SidebarStorageOwner`: one v1→v2 migration owner and explicit handover that
  retires the old writer.
- `ContextMenuRegistry`: target resolution, availability, ordering, execution
  and disposal for phase-5 Git/preview/attachment actions.
- `WorkspaceUiStateService`: one live owner for expanded folders and the active
  Code pane tab, with snapshot/restore support.

`ui/src/workspace/contracts.test.ts` exercises a fake Git lane, command and
context action alongside diagnostics/tests and one workspace host, including
apply-hold release and save.

## Delivered phase-3 seams

- `AgentContextItem` carries separate live provider text and redacted retained
  text/digests; `agent_preview_context` exposes validation without provider
  calls.
- `engine_secrets::{scan_text, redact_text}` provide value-free findings and
  value-bearing redacted copies with fail-closed limits.
- `ui/src/agent/contextExtensions.ts` provides the single composer extension
  host for phase-5 attachment sources.

`crates/engine/tests/agent_context_contract.rs` checks the DTO shape and the
secret scanning/redaction boundary.

## Blockers before phase-5 approval/implementation

1. Complete the remaining live TypeScript/regression matrix. The refreshed
   phase-4 package and isolated AppImage smoke check are already recorded in
   `target/post-0.1-bundle/2026-12-27-a832b07`.
2. Amend the phase-4 spec/plan with the delivered apply-hold, UI-state and
   context-menu names; record phase-3 shared-file ownership and the phase-5
   mutating-tool classification decision.
3. Approve phase-5 spec/plan and P5-1..P5-12, including snapshot/preference
   ownership and conditional Git/replace gates.
4. Register the phase-5 attachment composer module and accept the phase-6
   snapshot/history/trust/preference handoff before those features start.
