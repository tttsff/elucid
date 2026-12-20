# Engine 0.1 final-review bug-level dispositions

This record closes the bug-level medium findings left by the single final
whole-0.1 OCR review (`0bdb386..HEAD`, 2026-12-20, 0 critical, 24 high, 185
medium, 190 low). The package-build tally of 16 remaining bug-level medium
findings was reduced by one fix in `0fcdcec` (embedding-job early-exit state)
and the other fifteen are dispositioned here.

All fifteen are either not defects under the current architecture or accepted
0.1 design/residual limitations. None is an open bug-level medium finding.
The two accepted security design items and the accepted bug-level limitations
remain documented limits of the 0.1 model, not silent omissions.

## Dispositions

1. **WebSocket wrapper `newTarget` (`agents/browser/recorder.js`) — no defect.**
   The review's own analysis concluded that no change was needed: the default
   `Proxy` forwarding behavior preserves the constructor's static properties,
   prototype access and instance behavior, and the recorder's global install
   guard prevents double wrapping.

2. **Trace URL rewriting for fetches (`agents/browser/recorder.js`) — accepted
   design.** While an Action is live, same-origin fetch/XHR URLs are prefixed
   with the origin-bound trace path so the loopback gateway can associate the
   request with that Action. The gateway strips the prefix before forwarding to
   the app. The resulting `response.url` is intentionally different; the
   review itself found no blocking defect.

3. **Compile-time workspace agent fallback (`apps/desktop/src-tauri/src/lib.rs`)
   — accepted residual.** Bundled desktop builds resolve the pinned
   OpenTelemetry agent and Engine extension from the app resource directory,
   and explicit environment overrides win. The compile-time source-tree
   fallback remains only for unbundled development. Missing resources report
   tracing unavailable rather than being presented as a packaged path.

4. **Maven treated as an instrumentation prerequisite
   (`crates/adapters/src/jvm.rs`) — no defect.** `JvmAgentPaths::missing`
   checks the JDK, the OTel agent and the Engine extension only; it never
   included Maven. Maven is required only by the Maven prep node. This finding
   was not reproducible in the reviewed code.

5. **Scan cache key omits `ScanPolicy` (`crates/code/src/scan.rs`) — accepted
   latent API caution.** The engine constructs a fresh `ScanCache` when policy
   changes or the index is rebuilt, and policy filtering happens before cache
   lookup. Provider outputs are policy-independent. A caller that manually
   reuses one cache across policy changes would still be responsible for
   handling that, but no current path does so.

6. **Inferred OTLP links repeated on re-assembly
   (`crates/evidence/src/assembler.rs`) — no defect.** Linking only proceeds
   for a unique server match, and an existing link to the same server
   trace/span returns early. Re-running assembly over the same trace is
   idempotent.

7. **Manual start overwrites the saved manual plan
   (`crates/engine/src/engine.rs`) — accepted design.** A manual start
   persists the manually entered run plan for that project, as required by the
   approved M2 plan. This is an intentional behavior and is recorded as a
   known limitation rather than a defect.

8. **LSP single pending-slot race (`crates/languages/src/lsp/client.rs`) — no
   defect.** Requests are serialized through `&mut LspClient`. The pending id
   is set before the request is sent and read by the reader under the same
   mutex; a timeout marks the client failed, so no later request can race a
   stale response against a newly set pending id. Nonmatching responses are
   safely ignored.

9. **Supervisor process start-time granularity
   (`crates/launch/src/supervisor.rs`) — accepted residual.** Ownership checks
   combine the PID/PGID shape, the process start time and the inherited
   `ENGINE_SESSION_ID` marker; `40d6af2` additionally keeps records when the
   marker is unreadable rather than deleting the only evidence. Reuse of the
   same PID within the same start second with the same session marker is an
   accepted low-probability residual.

10. **Port allocation TOCTOU (`crates/launch/src/run.rs`) — accepted
    limitation.** The probe binds and drops a preferred ephemeral port before
    the child is spawned. An arbitrary child process cannot inherit a reserved
    socket without cooperating, so this remains an inherent race; bind failure
    surfaces through the bounded readiness error and log tail. The review
    suggested documenting this rather than claiming a generic race-free
    handoff.

11. **Oversized LSP frames are fatal (`crates/languages/src/lsp/protocol.rs`)
    — accepted fail-closed design.** The frame cap is a memory-safety bound. An
    oversized frame fails that provider with a clear reason while grammar,
    UCM, search and the rest of the engine remain usable. The review allowed
    documenting this fatal-by-design behavior.

12. **Exact-vector save content-hash scan (`crates/store/src/search.rs`) —
    accepted performance note.** Vector batches are bounded and saves now
    return errors for missing or changed chunks instead of silently dropping
    vectors (`b36c4dd`). The remaining linear lookup is an acceptable 0.1
    performance characteristic.

13. **Payload GC ignores AI/raw references (`crates/store/src/lib.rs`) — no
    defect.** AI source descriptors carry action/step identifiers and labels,
    not payload hashes; raw evidence is stored inline as JSON; payload
    references are confined to `steps.value_refs`. The claimed orphan-payload
    references therefore do not exist in this schema.

14. **Action pinning does not protect shared-trace evidence end to end
    (`crates/store/src/migrations/0010_retention.sql`) — no defect / action-
    scoped pinning.** Retention removes unpinned actions and their own steps;
    pinning is deliberately scoped to the action row. Sharing a trace for
    correlation does not transfer ownership of another action's steps, and the
    cascade does not delete a pinned action's own steps. This was already
    dispositioned with the high findings.

15. **Preview URL base-path handling (`ui/src/components/PreviewPane.tsx`) —
    no defect.** The gateway always constructs `preview_url` as an origin
    (`http://<loopback>/`); the target route is carried separately in
    `previewPath`. There is no base path or query in the origin that the pane
    could lose.

## Related accepted residual

Spring detection still uses substring evidence in build files, so a project
that merely mentions `spring-boot` in a comment or unrelated string can be
classified as Spring-capable. The main finding (no Gradle support) was fixed by
`d32bcd5`, which added `build.gradle` and `build.gradle.kts` scanning. The
remaining false-positive surface is an accepted heuristic limitation; it affects
optional inferred enrichment, not the inventory, search or source-read paths.

## What remains

- The package-build tally of 16 remaining bug-level medium findings is now
  fully dispositioned: one fixed in `0fcdcec` and fifteen recorded above
  (seven no-defect, eight accepted design/limitations). No open bug-level
  medium finding remains from the final review.
- Beyond those, the final review has 59 non-bug medium entries still
  untriaged (19 performance, 26 other, 12 maintainability, 2 test), 2 accepted
  security design items, and 190 low findings still untriaged. Two file batches
  reported `review_limit_reached`.
- The source fixes after the current package build (`0fcdcec`) are not packaged
  yet. A package rebuild and clean-install recheck remain required.
- AUR publication, the Engine licence decision, a combined full licence-text
  bundle, macOS packaging/signing and the Mac clean-machine lifecycle remain
  external or unverified items.

No 0.1 completion is claimed by this record.
