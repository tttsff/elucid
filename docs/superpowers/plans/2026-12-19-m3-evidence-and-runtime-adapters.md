# M3 Evidence and Runtime Adapters Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Deliver M3's deep, honest runtime flow: authenticated OTLP HTTP/protobuf/gRPC and engine-agent ingestion, conservative Action formation and correlation, raw evidence/source/UCM linking, values with deterministic redaction, a framework-free JVM runtime adapter with optional Spring Boot enrichment, React component/handler mapping, and the Spring Boot + React onboarding acceptance — while keeping every adapter optional and the M0–M2 paths green.

**Architecture:** A new `adapter-api` contract (detect → plan → instrument → map, plus browser mapping) is consumed by the Engine and implemented by a new optional `adapters` crate; `apps/desktop` is the only place that registers built-ins. `crates/gateway` accepts OTLP JSON, HTTP/protobuf and gRPC plus an authenticated agent hello and preview WebSocket; `crates/evidence` normalizes spans to Steps, preserves links/frames/raw evidence, and forms/merges Actions conservatively. A new Java agent artifact (`agents/jvm`, an OpenTelemetry Java agent extension) emits user-code method spans and a handshake; a Maven-based JVM fixture and a Spring Boot + React fixture exercise the full path. A session values mode and content-addressed payload store implement the privacy model.

**Tech Stack:** Rust 2024 (pinned 1.100.1), Tokio, Axum 0.8, tonic 0.14.11, prost 0.14.6, opentelemetry-proto 0.33.1, reqwest (rustls), SQLite WAL, nix process groups, Tauri 2.13, TypeScript/React 19, Vitest, Playwright, JDK 21, Maven, OpenTelemetry Java agent 2.34.0, OpenTelemetry Java agent extension API 2.34.0-alpha, Spring Boot 4.2.1, Node 24.

**Spec:** [docs/superpowers/specs/2026-12-19-universal-engine-design.md](../specs/2026-12-19-universal-engine-design.md), especially §4.3–§4.4, §6.4, §7, §8 (model, correlation, source resolution, capture channels, values), §12.1–§12.2 and milestone M3. The M2 plan and READMEs describe the current baseline.

## Global Constraints

- M3 is evidence and runtime adapters only. No AI layer, command-palette/keymap/design-gallery work, packaging, Windows, Python/Node/.NET adapters, external-browser capture, cloud-resource semantic adapters or DAP (M4/M5). Existing M0–M2 behaviour and the M2 final-review guarantees must stay green.
- Adapters are optional. The Engine core depends only on `adapter-api`, never on `adapters`; a core build/test with zero registered adapters must pass understanding, reading, manual run, browser/OTLP ingest, and capability tests. `apps/desktop` registers built-ins. Language providers are not adapters.
- OTLP and agent traffic is loopback-only and authenticated with the session token. JSON, HTTP/protobuf and gRPC must all be accepted; the token is never logged or rendered. Engine never installs or auto-downloads runtime/agent artifacts at runtime. The JVM agent artifact is built/tested with JDK 21 + Maven and is configured by path; if absent the JVM adapter reports unavailable and the app still launches the node without tracing.
- Adapters never edit project source. Instrumentation fails open, is versioned/compatibility-declared, applies caps/filters and never stalls the app. Method spans cover application code only; library/JDK/framework-internal methods are excluded; duplicate OTel instrumentation must not duplicate/loop spans.
- Source provenance is honest: `direct`, `mapped`, `inferred` or `unknown`; no backend span is invented for a browser request without one; inferred links require unique evidence, carry reason/confidence and are shown distinctly. UCM facts never become runtime Steps. File hashes support drift warnings.
- Values mode is off by default and per-session. Redaction is deterministic and applied at capture before storage/logging/AI context; Authorization/Cookie/Set-Cookie/token/password/secret patterns and textual secret heuristics are redacted; SQL literals are masked always; bodies are content-addressed, size-capped and truncated honestly; disabling stops new capture immediately. No key/secret may appear in logs, database rows, capability output or fixtures.
- Spring Boot enrichment is optional and removable: the JVM adapter, OTLP/OTel path, UCM navigation and search must pass with the Spring adapter unregistered.
- JVM tests and the OTel agent/fixture builds require JDK 21 and Maven; tests gate on their presence and CI installs them (the local environment provides JDK 21 at `/home/elam/opt/jdk21` and can use a Maven wrapper). Rust/UI unit and M0–M2 suites must not require Java/Maven. All tests are deterministic, offline after dependency preparation, and bounded.
- Engine↔UI JSON stays camelCase and enum values snake_case. Commits are per task. One fresh-context final whole-branch review at the end; every Important finding is fixed; no second review afterwards.

## Review Focus

1. **Agent absent or broken.** A JVM project with no Java agent/JDK/OTel artifact, a missing extension, or a crashing exporter must still launch and produce baseline process evidence; capability readout must say why, never claim method tracing.
2. **Duplicate or lying method spans.** OTel HTTP/SQL spans and the custom method extension must not produce duplicate/looping spans; JDK/library/proxy methods must not appear as application spans; a failed OTel exporter must leave the app serving. (Task 7 Java tests; Task 8 Engine e2e.)
3. **Action identity under partial, late and multiple traces.** Browser and backend spans can arrive in either order; an Agent/OTLP root first, a browser root later; multiple fetches; failed propagation. No duplicate Actions, no invented server Steps, no merging on timing alone, inferred links only when unique and labelled.
4. **Privacy of values.** No Authorization/Cookie/token/password/secret payload may be stored, logged, shown or sent as AI context; values mode off must capture nothing; disabling must stop capture; truncation/binary/oversize must be visible and honest.
5. **Provenance and drift.** Direct/mapped/inferred/unknown, call-site frames, library collapse, UCM links and file-hash drift must be truthful; removing Spring/React/JVM adapters must not break reading/search/UCM; onboarding must not depend on a framework name in the core.

---

## File Structure

```
crates/adapter-api       Runtime/browser adapter traits, registry, contexts, capabilities
crates/adapters          Optional built-ins: JVM, Spring Boot enrichment, React mapping
crates/domain            Action/Step/SourceRef/Frame/link/raw-evidence/value DTOs
crates/evidence          OTLP JSON/protobuf normalization, redaction, correlation, story
crates/gateway           OTLP HTTP JSON/protobuf, gRPC, agent hello, preview scripts
crates/store             Migration 0008 evidence extensions and payload/raw storage
crates/engine            Adapter registry integration, incoming Actions, capabilities, values mode
agents/jvm               OpenTelemetry Java agent extension (method spans, handshake)
agents/browser           Generic recorder plus React mapping script
crates/adapters tests    Contract/fixture tests with/without built-ins
apps/desktop             Registers built-in adapters and configured agent paths
fixtures/jvm-plain       Framework-free Maven JVM fixture (method spans, source, failure)
fixtures/web-spring      Spring Boot 4 + React + H2 + external-call onboarding fixture
```

### Task 1: Adapter contract, registry, capabilities and zero-adapter core

**Files:**
- Create: `crates/adapter-api/Cargo.toml`, `crates/adapter-api/src/lib.rs`, `crates/adapter-api/src/registry.rs`
- Modify: `Cargo.toml` workspace members; `crates/engine/Cargo.toml`; `crates/engine/src/lib.rs`, `crates/engine/src/engine.rs`; `crates/launch/src/plan.rs`; `apps/desktop/src-tauri/src/lib.rs` registration seam (empty registry); `ui/src/types.ts`, `ui/src/components/CapabilityBadge.tsx`; M2 capability tests/fixtures
- Test: `crates/adapter-api/tests/contract.rs`, `crates/engine/tests/adapters.rs`, `crates/engine/tests/capabilities.rs`, `ui/src/components/CapabilityBadge.test.tsx`

**Interfaces:**
- `pub trait RuntimeAdapter: Send + Sync`: `id() -> &'static str`, `version() -> &'static str`, `detect(&DetectionContext) -> Vec<AdapterDetection>`, `plan(&AdapterDetection, &PlanContext) -> Vec<RunPlan>`, `instrument(&RunNode, &InstrumentContext) -> Result<Instrumentation, AdapterError>`, `map(&mut Step, &MapContext) -> MapOutcome`, `capabilities(&CapabilityContext) -> Vec<RuntimeCapability>`.
- `pub trait BrowserAdapter: Send + Sync`: `id`, `version`, `detect(&DetectionContext) -> Option<BrowserDetection>`, `script() -> BrowserScript`, `map(&mut Step, &MapContext) -> MapOutcome`.
- `AdapterRegistry` with `register_runtime`, `register_browser`, `plan_candidates(&DetectionContext) -> Vec<RunPlan>`, `instrument(&mut RunPlan, &InstrumentContext) -> InstrumentReport`, `map(&mut Step, &MapContext)`, `runtime_capabilities(&CapabilityContext) -> Vec<RuntimeCapability>`, `browser_scripts(&DetectionContext) -> Vec<BrowserScript>`. Adapter panics/errors are isolated into capability reports; registration order is deterministic.
- `DetectionContext { root: &Path, files: &ProjectFiles }`, `PlanContext { root: &Path, files: &ProjectFiles }`, `CapabilityContext { root: Option<&Path>, files: Option<&ProjectFiles>, active_agents: &[AgentSummary] }`; `AgentSummary { agent_id, agent_version, protocol_version, pid }`, `InstrumentContext { project_root: &Path, session_id: &SessionId, gateway: GatewayEndpoints }`, `GatewayEndpoints { otlp_http_endpoint, otlp_grpc_endpoint, ingest_token, agent_endpoint }`, `MapContext { root: &Path, files: &ProjectFiles }`. `AdapterDetection { adapter_id, framework: Option<String>, confidence: DetectionConfidence, evidence: Vec<PlanEvidence> }`; `DetectionConfidence { High, Medium, Low }`; `BrowserDetection { adapter_id, evidence: Vec<PlanEvidence> }`; `BrowserScript { id, version, source: &'static str }`; `Instrumentation { env: BTreeMap<String,String>, args: Vec<String>, agents: Vec<AgentDeclaration>, capabilities: Vec<RuntimeCapability> }`; `AgentDeclaration { adapter_id, agent_id, agent_version, protocol_version }`; `InstrumentReport { applied: bool, agents: Vec<AgentDeclaration>, capabilities: Vec<RuntimeCapability>, errors: Vec<String> }`; `MapOutcome { changed: bool, inferred: bool }`; `RuntimeCapability { adapter_id: String, version: Option<String>, state: String, reason: Option<String> }`; `AdapterError` is a `thiserror` enum for detection/plan/instrument/map failures.
- `Engine::new(data_dir)` uses an empty registry; `Engine::new_with_adapters(data_dir, Arc<AdapterRegistry>)` is used by the desktop app. `Capabilities.runtime_adapters` becomes `Vec<RuntimeCapability>` and is computed from the registry plus session agents; the M2 literal entry is removed. With no registered runtime adapter the Engine reports one explicit `unavailable` entry (`no runtime adapter is registered`) so backend tracing is never silently absent. `Engine::run_plan_view` includes adapter `plan_candidates` after the generic detection and uses one fingerprint for the combined candidate set. `PlanSource` gains `Adapter`; launch capability and UI source labels handle it. The Engine struct never imports `engine_adapters`.
- `GatewayEndpoints.agent_endpoint` points at the new agent intake (Task 3).

- [ ] **Step 1: Write failing adapter contract tests** with a fake runtime adapter (detect JVM-ish fixture, plan node, instrument env, map a Step, capability) and a fake browser adapter (script + map). Assert the registry orders results, isolates a panicking adapter, and returns no capabilities for the zero-adapter registry.
- [ ] **Step 2: Run the tests; expect unresolved types/registry.**
- [ ] **Step 3: Implement the traits, registry, errors and Engine seam; make the core's existing tests compile with an empty registry. Do not import adapter crate types into `crates/engine`.**
- [ ] **Step 4: Add the zero-adapter Engine test** (read/search/manual session and browser/OTLP evidence still work; runtime adapters empty) and a fake-adapter capability test. Run the targeted tests and the M0–M2 suites.
- [ ] **Step 5: Commit** — `feat: define runtime adapter contract and registry`.

**Task 1 result (2026-12-19):** Created `crates/adapter-api` (runtime/browser adapter contracts, ordered registry with panic isolation, plan candidates, instrumentation application, mapping, capabilities, browser scripts), added `PlanSource::Adapter`, `Engine::new_with_adapters` and adapter plan candidates with a combined detection fingerprint while `Engine::new` stays adapter-free. The Engine now reports an explicit no-registered-adapter capability instead of a hard-coded M2 string; capability/plan-source DTOs and UI readout include adapter identity/version. Tests: 4 adapter contract tests, 3 Engine integration tests (zero-adapter, adapter plan/capability/combined fingerprint/confirm/start), updated M2 capability tests, 87 UI tests. Gate: fmt/clippy/workspace tests/desktop check/UI tests/lint/build pass. Instrumentation application to sessions and browser-script injection remain Tasks 8/10. Commit `feat: define runtime adapter contract and registry`.

### Task 2: Evidence model, migration 0008, raw evidence and payload storage

**Files:**
- Modify: `crates/domain/src/evidence.rs`, `crates/store/src/lib.rs`, `crates/store/src/migrations/0008_evidence.sql` (new), `crates/store/tests/*`, `ui/src/types.ts`, `ui/src/components/StoryPane.tsx`, `crates/evidence/src/{normalize.rs,assembler.rs,story.rs}` and existing Step constructors
- Test: store migration/roundtrip/backward-compatibility tests; domain serde tests; UI labels for the added kinds

**Interfaces:**
- `Step` gains defaulted fields: `links: Vec<StepLink>`, `language: Option<String>`, `process_id: Option<String>`, `adapter: Option<AdapterProvenance>`, `raw_evidence: Option<RawEvidence>`, `values: Vec<ValueRef>`. `StepKind` gains `Cache`, `QueuePublish`, `QueueConsume`, `CloudCall` and `Log`; `Stage` gains `Cloud`; `Frame` gains `module: Option<String>`. `Action` gains optional root provenance (`source: browser|otlp|command|other`, optional adapter/agent metadata) so the UI can show where an Action came from without inferring it from labels.
- `StepLink { trace_id: TraceId, span_id: SpanId, provenance: LinkProvenance, reason: Option<String>, confidence: Option<f32> }`; `LinkProvenance { Propagated, Inferred, Related }`; `AdapterProvenance { adapter_id, version, agent_id: Option<String>, agent_version: Option<String> }`; `RawEvidence { source: String, received_at_ms: i64, payload: Value, truncated: bool }`; `ValueRef { hash: String, media_type: Option<String>, size: u64, truncated: bool, redaction: RedactionState }`; `RedactionState { Clean, Redacted, Partial }`; `Payload { hash, media_type, content: Vec<u8>, truncated: bool, redaction }`.
- Migration 0008 adds nullable/defaulted Step columns (`links`, `language`, `process_id`, `adapter`, `raw_evidence`, `values`), an Action root-provenance column, and a content-addressed `payloads` table; old rows deserialize to defaults. Store methods `insert_step`/`list_steps`/`load_payload`/`insert_payload` round-trip all fields; raw evidence is size-bounded before storage; payload content is returned only through explicit store APIs.
- Existing Step producers get defaults; `Save`/`Story`/UI Step JSON includes the new fields (undefined-safe for old stored rows).

- [ ] **Step 1: Write failing serde/migration/store tests**: old Step JSON without new fields loads; new fields round-trip; migration 7→8 creates backup and preserves existing actions/steps; payload dedupes by hash and is content-addressed; raw evidence over the bound is rejected/truncated honestly.
- [ ] **Step 2: Run; expect missing fields/table.**
- [ ] **Step 3: Add domain types, migration, store mapping and deserialization defaults; update constructors and TS types.**
- [ ] **Step 4: Run store/domain/evidence tests and M0–M2 regression suites.**
- [ ] **Step 5: Commit** — `feat: extend evidence with links, raw evidence and payload references`.

**Task 2 result (2026-12-19):** Added Step `links`/`language`/`process_id`/`adapter`/`raw_evidence`/`values`, Action root provenance, StepKinds `cache`/`queue_publish`/`queue_consume`/`cloud_call`/`log`, Stage `cloud`, and Frame `module`. Migration 0008 adds the evidence columns (value references use the non-reserved `value_refs` column), the action provenance and a content-addressed `payloads` table; the migration runner now names backups from the applied prefix before pending migrations. The store round-trips all new fields, keeps old rows defaulted, verifies payload SHA-256 hashes, dedupes payloads by hash, and rejects raw evidence above its explicit bound (bounded helpers mark truncation). UI types and Story labels cover the new kinds/stage; old Step JSON is undefined-safe. Tests: domain 5, store suites (v7→v8 preservation/backup, evidence round-trip, payload hash/dedupe, raw-evidence bound), 88 UI tests; full gates pass. Raw-evidence production/redaction remains Tasks 4/6, UCM linkage Task 5, values UI Task 6. Commit `feat: extend evidence with links, raw evidence and payload references`.

Per user instruction (round 55), the single M3 whole-branch review gate must be run with Alibaba's `open-code-review` (OCR) skill; fix every Critical/High/Important finding and do not run a second review.

### Task 3: OTLP HTTP/protobuf + gRPC, agent handshake and authenticated ingest

**Files:**
- Modify: `crates/gateway/Cargo.toml` (`opentelemetry-proto`, `tonic`, `prost`), `crates/gateway/src/{lib.rs,ingest.rs}`, new `crates/gateway/src/grpc.rs`; `crates/engine/src/pipeline.rs`, `crates/engine/src/engine.rs` env/agent state; tests in gateway/engine
- Test: gateway HTTP JSON/protobuf/gRPC/auth/agent-hello; Engine session env and agent capability tests

**Interfaces:**
- `GatewayMessage` gains `AgentHello(AgentHello)`; protobuf/gRPC decode into the same canonical OTLP JSON the JSON endpoint uses, so no protocol type crosses into the Engine. `AgentHello { agent_id, agent_version, protocol_version, pid: Option<u32>, attributes: Value }`; `AGENT_PROTOCOL_VERSION = 1`.
- Gateway accepts `POST /v1/traces` with `application/json` and `application/x-protobuf`, and an OTLP gRPC `TraceService/Export` on a third loopback listener; both require the session bearer token and exact loopback Host/Origin policy. The gRPC endpoint is exposed through `GatewayHandle.otlp_grpc_url`; the session ingest token is the gRPC bearer token. The Engine adds `ENGINE_OTLP_GRPC_ENDPOINT`, `ENGINE_AGENT_ENDPOINT` and `ENGINE_AGENT_TOKEN` alongside the existing HTTP endpoint and standard `OTEL_*` guidance.
- `POST /v1/agent/hello` on the ingest listener (authenticated, loopback) emits `AgentHello`; the pipeline records `AgentSummary` in the active session and `Capabilities.agents` exposes ids/versions/protocol/pid. A malformed/oversized/wrong-token request is rejected without affecting the session; ingest bodies are bounded to 8 MiB.
- Proto decoding maps to the same canonical OTLP shape used by the JSON normalizer in the gateway; malformed protobuf is 400, never panics. The gRPC policy layer checks the request authority/Host and Origin against the loopback/preview allowlists before the service-level bearer check.
- `Engine::start_session` sets `ENGINE_AGENT_ENDPOINT`/`ENGINE_OTLP_GRPC_ENDPOINT` for adapters and the existing HTTP env remains for M0 fixtures.

- [ ] **Step 1: Write failing gateway tests** for HTTP/protobuf and gRPC with the correct token, missing/wrong token, malformed bodies, content/media rejection, the gRPC loopback-authority/origin policy, oversized bodies, agent hello, and Engine session env/agent capability tracking.
- [ ] **Step 2: Run; expect missing routes/services/types.**
- [ ] **Step 3: Implement protobuf/gRPC services, token validation, hello routing, Engine env and agent state.**
- [ ] **Step 4: Run gateway/engine tests; M0 JSON OTLP still passes.**
- [ ] **Step 5: Commit** — `feat: accept OTLP protobuf, gRPC and agent handshakes`.

**Task 3 result (2026-12-19):** Added authenticated OTLP HTTP/protobuf and gRPC ingestion plus `/v1/agent/hello`. The gateway decodes protobuf and gRPC into the same canonical OTLP JSON used by the HTTP JSON endpoint (no protocol type enters the Engine), returns OTLP-shaped responses, enforces the per-session bearer token, media types and an 8 MiB body limit, and guards gRPC with a tower policy for loopback authority and preview origin. Agent hellos require protocol version 1 and are tracked by the pipeline as sorted AgentSummary records in the active session; `Capabilities.agents`, `CapabilityContext.active_agents` and the Engine env (`ENGINE_OTLP_GRPC_ENDPOINT`, `ENGINE_AGENT_ENDPOINT`, `ENGINE_AGENT_TOKEN`) expose this to adapters/UI. Tests: 22 gateway tests (JSON/protobuf/gRPC auth, malformed/oversized/media, authority/origin policy, agent hello) and the Engine `agent_ingest` integration test; 89 UI tests. Full gates pass. Malformed/oversized/wrong-token requests are rejected without affecting the session. Commit `feat: accept OTLP protobuf, gRPC and agent handshakes`.

### Task 4: OTLP normalization, Action formation and Story correlation

**Files:**
- Modify: `crates/evidence/src/{normalize.rs,assembler.rs,story.rs,lib.rs}`, `crates/engine/src/pipeline.rs`, `crates/store/src/lib.rs`, `crates/domain/src/evidence.rs`, `ui/src/components/StoryPane.tsx`, `ui/src/types.ts`
- Test: evidence/engine correlation, story and store tests; UI StoryPane label tests

**Interfaces:**
- `normalize_otlp_trace` (JSON) and the protobuf path preserve trace/span/parent ids, span links, timing, status/errors, service/process/language/agent metadata, code attributes and frames; map HTTP server/client, DB, method (engine/JVM method marker), messaging producer/consumer (queue), cache, log/exception and cloud/external hints; mask SQL literals; attach bounded raw evidence (value payload capture/redaction remains Task 6).
- `ActionAssembler::handle_otlp_steps` creates a conservative Action for an unassigned root: HTTP server root → `ActionKind::InboundRequest` with `label "<METHOD> <route-or-path>"`, other roots → `Background`; only an unlinked root starts an Action. Attaches all steps by trace, preserves `action_traces`, merges a late browser root into an existing action (UI root joins, kind/label update, no duplicate action) and merges late OTLP into a browser action. Root completion is reflected honestly; no server step is invented.
- Inferred links: only when a browser client Step has no backend span in its trace and exactly one OTLP HTTP server Step (with a known service identity) matches method/path within a bounded time window; record a `StepLink` with `Inferred` provenance, reason and confidence, do not attach the foreign Step to the Action. Ambiguous cases produce no link.
- Story builder titles/depths for inbound HTTP, methods, DB and external calls; UI labels for ActionKind/StepKind and inferred-link markers. Idempotent re-delivery by trace/span id.

- [ ] **Step 1: Write failing tests** for a server root becoming an inbound Action, browser start + OTLP join, OTLP-root-first + late browser merge, multiple traces on one browser Action, duplicate delivery, no invented server step, and unique-vs-ambiguous inferred link.
- [ ] **Step 2: Run; expect missing correlation paths.**
- [ ] **Step 3: Implement normalizer/Action/Story behavior and store queries; update Story UI labels.**
- [ ] **Step 4: Run evidence/engine/UI tests and M0–M2 evidence tests; verify the M0 click Story remains one UI→HTTP→server→DB trace.**
- [ ] **Step 5: Commit** — `feat: correlate OTLP and browser actions conservatively`.

**Task 4 result (2026-12-19):** Extended OTLP normalization with span links, resource/process/language/adapter-agent metadata, code attributes, bounded call-site frames (including `engine.frames`), exception/error state, method/queue/cache/cloud/log kind mapping, external-host stages, bounded raw evidence and deterministic SQL-literal masking in both attributes and raw evidence. Action formation now creates InboundRequest/Background Actions for unlinked HTTP-server/other roots with root provenance, completion, labels and source refs; late browser roots merge an existing OTLP Action in place; browser Actions can adopt steps from another trace via the root span; duplicate roots/starts are idempotent; no server Step is invented. Inferred links arise only for a trace lacking backend Steps, with exactly one matching OTLP HTTP server Step with a known service inside the time window, and never attach the foreign Step. Added store merge/add-trace/lookup/session-step queries, Story ordering coverage, ActionKind labels and visible inferred-link markers. Tests: 36 evidence tests, store correlation test, 90 UI tests, full workspace (60 test targets) green. Value payload capture/raw-evidence UI/UCM/drift remain Tasks 5–6. Commit `feat: correlate OTLP and browser actions conservatively`.

### Task 5: UCM links, source drift, raw evidence view and library collapse

**Files:**
- Modify: `crates/domain/src/evidence.rs` (`SourceRef` UCM linkage), `crates/engine/src/{engine.rs,run.rs}` source/UCM lookup, `crates/evidence` source resolution, `ui/src/components/{StoryPane,CodePane}.tsx`, `ui/src/App.tsx`, `ui/src/types.ts`, `crates/ucm` query API if needed; tests
- Test: UCM link resolution, drift/file-hash, raw evidence UI, library-frame collapse/inferred-link UI

**Interfaces:**
- `SourceRef` gains an optional `ucm_node_id`; a resolved source location is linked to the containing/enclosing UCM node (or explicit unknown). Query API does not turn UCM facts into Steps.
- Source resolution preserves `direct` for JVM/OTel code attributes and `mapped` for source maps; browser/JVM frames carry application flags; library frames are collapsed in the Story while raw evidence retains them. SourceRef hash is compared with the current file for a visible drift warning; recorded evidence remains viewable.
- Story Step detail renders bounded raw evidence (with redacted/bounded marker), links and source resolution; no raw evidence is exposed without the Step context. The Code pane can open the UCM node and show drift.
- The UI has a deterministic source-resolution label for every Step and no false direct claim when only a heuristic/unknown exists.

- [ ] **Step 1: Write failing tests** for UCM node linkage, direct/mapped/inferred/unknown resolution, frames application classification, drift after a file edit, raw evidence redaction/bound, and UI collapse labels.
- [ ] **Step 2: Run; expect missing APIs/fields.**
- [ ] **Step 3: Implement UCM/source/drift/raw-evidence UI and APIs.**
- [ ] **Step 4: Run targeted and M0–M2 UI/evidence suites.**
- [ ] **Step 5: Commit** — `feat: link observed source to UCM and expose raw evidence honestly`.

**Task 5 result (2026-12-19):** Added `UcmQuery`-style `enclosing_node` (inner span, resolved confidence, kind) and linked observed `SourceRef`s to UCM nodes for OTLP code attributes, call-site frames and source-mapped browser frames. `SourceRef.ucm_node_id` is navigation metadata only; UCM facts never become Steps. `read_source` now returns the current SHA-256 file hash; the UI shows a drift warning/badge when captured and current hashes differ while raw evidence remains viewable. Story step detail (selected step only) renders source resolution, UCM-linked marker, links/reasons, application frames with collapsed library frames, bounded raw evidence with truncation marker, and an explicit no-backend-trace note. Browser and terminal steps now record bounded raw evidence; terminal command Actions carry `command` provenance. Code pane exposes source resolution, UCM-link action and drift; the Structure pane receives/focuses the selected step's UCM node via keyed initialization; source drift and UCM focus are covered by App-level tests. Raw evidence redaction remains Task 6. Tests: UCM query test, 37 evidence tests, Engine read_source hash assertion, 95 UI tests; full gates pass. Commit `feat: link observed source to UCM and expose raw evidence honestly`.

### Task 6: Values mode, deterministic redaction, payload store and UI

**Files:**
- Modify: `crates/evidence/src/redact.rs` (new), `crates/evidence/src/lib.rs`, `crates/store` payload APIs (Task 2), `crates/gateway/src/{lib.rs,proxy.rs}` (values config), `agents/browser/recorder.js` (capture only when enabled), `crates/engine/src/{engine.rs,run.rs,pipeline.rs}` (session values mode, `SessionInfo`), `apps/desktop/src-tauri/src/commands.rs` (`set_values_mode`), `ui/src/{types.ts,api.ts,App.tsx}`, `StoryPane`, tests
- Test: redaction unit tests, values-off/toggle/disable, payload dedupe/truncation/binary, browser capture/redaction, UI tests

**Interfaces:**
- `Engine::set_values_mode(bool)` toggles the active session immediately; `SessionInfo.values_mode` reflects it; values off by default. The preview recorder receives the session mode and polls `/_engine/config` with its token; redaction is always enforced in the Engine at the capture/storage boundary (the JavaScript recorder never needs a second, drifting redaction implementation), and the assembler independently observes the same mode flag so disabled/late values are dropped. Authorization, Cookie, Set-Cookie, password/token/secret/common auth fields and textual secret heuristics are always redacted; SQL literal masking is always on. Values are only captured for text content types and bounded; binary/oversize are metadata/truncated with markers. SQL parameters exposed by OTel/agent attributes (for example `db.query.parameter.*`) are captured only in values mode and redacted. The UI shows the values state and Step payload previews; disabling stops new capture immediately.
- Payloads are stored once by content hash; raw evidence is redacted/bounded before storage; no secret values in logs, capability JSON or DB columns not gated by the values model. Existing secret-bearing headers are never stored raw.

- [x] **Step 1: Write failing redaction/storage tests** with Authorization, Cookie, Set-Cookie, password/token/secret keys, JWT/Bearer patterns, SQL literals, body truncation, binary metadata, values-off and disable behavior; write UI tests for the toggle and Step values.
- [x] **Step 2: Run; expect missing redactor/mode/capture.**
- [x] **Step 3: Implement redaction, values session state, recorder capture and payload storage/UI.**
- [x] **Step 4: Run evidence/store/Engine/UI tests; verify no secrets in fixture storage/log paths.**
- [x] **Step 5: Commit** — `feat: add off-by-default values capture with capture-time redaction`.

**Task 6 result (2026-12-19):** Added the deterministic always-on redactor (`redact_text`/`redact_content`/`redact_value`, OTLP key/value entry walker, SQL literal masking) and applied it to OTLP attributes/raw spans, browser Steps/actions, terminal actions/steps and captured payload content before storage. Headers such as Authorization/Cookie/Set-Cookie, secret/token/password keys, Basic/Bearer tokens, JWTs, private keys and cloud keys are masked; SQL literals stay masked. Values mode is off by default, per-session, shared by `Engine`, the preview gateway and `ActionAssembler`; `SessionInfo.valuesMode` and `set_values_mode` expose it. The recorder receives the current mode, polls `/_engine/config` with its token, captures fetch/XHR text request/response bodies (and bounded binary metadata) only while enabled, and posts separate `values` events; the Engine re-checks the mode, redacts, truncates at 8 KiB, hashes and stores payloads, dedupes by content hash, and marks binary/truncated values. OTLP `db.query.parameter.*`, `engine.value.*` and HTTP body attributes are captured only in values mode. `ValueRef` gained optional `label`/`binary`; `read_payload` is exposed through the Engine/Tauri command; the Story panel shows label, media type, size, redaction, truncation, binary metadata and redacted text. The redactor is intentionally Engine-side rather than duplicated in the recorder, so there is one redaction implementation and raw values never reach the payload store. Tests: 4 redaction unit tests, normalizer raw/header and SQL redaction, values-on/off/disable assembler tests, SQL-parameter capture test, 7 new browser-e2e assertions (request/response values and payload reads), Engine mode default/toggle/payload test, terminal secret-redaction test, gateway config/injection update test, 3 UI values tests (SessionPanel toggle, App command wiring, Story payload previews). Full gates pass: fmt, clippy, workspace tests, desktop check, 98 UI tests, 0-warning lint and build. Commit `feat: add off-by-default values capture with capture-time redaction`.

### Task 7: JVM agent extension artifact (method spans, frames, errors, handshake, caps)

**Files:**
- Create: `agents/jvm/pom.xml`, `agents/jvm/mvnw`/wrapper, `agents/jvm/src/main/java/...` (agent extension, method instrumentation, hello, caps), `agents/jvm/src/test/java/...`, `agents/jvm/README.md`, `scripts/prepare-jvm-agent.sh` (pinned OTel agent download)
- Modify: `agents/jvm` tests and root docs as needed
- Test: Maven/Java tests using a local OTLP/hello stub and a small Java app; gated on JDK 21/Maven and the pinned OTel agent

**Interfaces:**
- Pinned OpenTelemetry Java agent `2.34.0` and extension API `2.34.0-alpha`; JDK 21. `agents/jvm/target/engine-jvm-agent.jar` is an OTel Java agent extension that registers an `InstrumentationModule` for application methods (package include/exclude config, caps on methods/depth/spans) and emits spans named `<Class>.<method>` with `engine.span.kind=method`, code file/line/function/namespace attributes, call-site frames (bounded JSON `engine.frames`), exception/error spans, and no instrumentation of JDK/library/agent internals. It must swallow its own failures and never throw into application code.
- On install, if `ENGINE_AGENT_ENDPOINT`/`ENGINE_AGENT_TOKEN` are present, the extension posts a hello (`agentId=engine-jvm`, version, protocol version) with the session token; absent env is a no-op. It reports unsupported protocols gracefully.
- The build requires JDK 21 + Maven; the OTel agent jar is fetched by the prepare script at a pinned URL/checksum for local/CI use, never at application runtime. The JVM agent tests run the fixture and assert method/source/error/cap behavior.

- [x] **Step 1: Write failing Java agent tests** for application method spans, source/frame attributes, exceptions, excluded library/JDK methods, method caps, duplicate/looping suppression against OTel HTTP/SQL instrumentation, a failing OTLP exporter that leaves the app serving, absent-env no-op and the hello stub.
- [x] **Step 2: Build the extension and prepare the pinned OTel agent; expect tests to fail until instrumentation exists.**
- [x] **Step 3: Implement the extension, build wrapper, pin/download script and README.**
- [x] **Step 4: Run Maven tests; assert the Java test app still answers when export fails and that empty/handshake env is a no-op.**
- [x] **Step 5: Commit** — `feat: add the JVM agent extension for method spans and handshake`.

**Task 7 result (2026-12-19):** Added the JVM extension Maven module (`agents/jvm`, wrapper 3.9.11, JDK 21, release 17) pinned to OpenTelemetry Java agent 2.34.0 (SHA-256 `da44154cea128257779c8a782b9651fd7c0c6aa177cd3810f9a867ac8509555d`) and extension API 2.34.0-alpha. `scripts/prepare-jvm-agent.sh` downloads the agent only for builds/tests; `agents/jvm/target/engine-jvm-agent.jar` is the extension artifact. The extension registers an `InstrumentationModule` and `AgentListener`, instruments non-synthetic/non-abstract application methods with `<Class>.<method>` spans carrying `engine.span.kind=method`, adapter id/version, `code.filepath`/`code.lineno`/`code.function`/`code.namespace`, bounded `engine.frames` caller JSON, and exception status/events; it excludes JDK, H2, framework, upstream-agent and Engine classes, supports include/exclude prefixes, source root, and unique-method/depth/total-span caps, and swallows its own failures. When `ENGINE_AGENT_ENDPOINT`/`ENGINE_AGENT_TOKEN` are set it posts the `engine-jvm` hello (protocol version 1) with bearer auth; absent env is a no-op and a rejected handshake is logged without breaking the app. Maven tests (4, 18.6 s) cover source/frames, error spans, absence of JDK/library/Engine method instrumentation with upstream HTTP/JDBC spans present, one method span per invocation, method/depth/span caps, a failing OTLP exporter with the app still serving, the hello stub/token, absent-env no-op and HTTP 426 handshake rejection. Tests skip cleanly if the pinned agent is not prepared. Commit `feat: add the JVM agent extension for method spans and handshake`.

### Task 8: JVM adapter, framework-free fixture e2e, capability and app registration

**Files:**
- Create: `crates/adapters/Cargo.toml`, `crates/adapters/src/lib.rs`, `crates/adapters/src/jvm.rs`, `crates/engine/tests/jvm_adapter.rs`, `fixtures/jvm-plain/{pom.xml,README.md,src/main/java/...}`
- Modify: `Cargo.toml`, `apps/desktop/src-tauri/src/lib.rs` (register built-in JVM adapter with configured artifact paths), `crates/engine` capabilities, docs
- Test: adapter detection/plan/instrument/map/capability tests; framework-free Engine e2e (gated)

**Interfaces:**
- `JvmAdapter::new(JvmAgentPaths)` implements `RuntimeAdapter`: detect Maven/Gradle/Java projects (POM/Gradle plus Java roots, Spring marker as evidence); plan a `PlanSource::Adapter` Maven candidate with prep (`mvn -q -DskipTests package`) and node (`java -jar target/<artifact>-<version>.jar`, port/readiness from fixture evidence); instrument JVM nodes with `JAVA_TOOL_OPTIONS`/`-javaagent` and OTel env (HTTP/gRPC endpoint, service name, session/agent handshake, `OTEL_*` resource/export settings) and returns an `AgentDeclaration`; map method/internal spans; capability states `available`/`attached`/`unavailable` with version/reason.
- App registers only built-ins; core `Engine::new` remains adapter-free. Missing artifacts/JDK produce an unavailable capability and launch without tracing (the node still runs). The framework-free fixture runs with the OTel Java agent + extension, emits method spans with direct source, and its Story has the method/error/source data. Tests are gated by JDK/Maven/artifact env and skip cleanly, never hanging CI.

- [x] **Step 1: Write failing JvmAdapter unit tests** with fake paths/POM/plan/instrument/capability/map; write a gated e2e for `fixtures/jvm-plain` verifying method spans, source/frames, capability attached and a planted exception.
- [x] **Step 2: Run; expect missing adapter/artifact handling.**
- [x] **Step 3: Implement the JVM adapter and fixture; register in the desktop app; ensure no core dependency on `crates/adapters`.**
- [x] **Step 4: Run gated JVM tests plus zero-adapter/core/M0–M2 regressions; assert both with and without artifacts.**
- [x] **Step 5: Commit** — `feat: add the framework-independent JVM runtime adapter`.

**Task 8 result (2026-12-19):** Added `engine-adapters` with `JvmAdapter`/`JvmAgentPaths`: POM/Gradle/Java-root detection (Spring marker as evidence), a Maven `PlanSource::Adapter` candidate (`mvn -q -DskipTests package`, runnable-jar node, preferred port from `application.properties`, `/health` or Spring actuator readiness, preview), JVM node instrumentation (`JAVA_TOOL_OPTIONS` with `-javaagent`, extension, include packages and source root; OTel OTLP HTTP/protobuf endpoint/token/service/resource/session export settings; agent hello env; `AgentDeclaration`), Java-span mapping to JVM provenance, and available/attached/unavailable capabilities. The Engine now instruments a runtime copy of the plan with live gateway endpoints before launching, keeps the original plan for the fingerprint/session record so tokens are never persisted, and maps OTLP Steps through the adapter registry. The desktop app registers the built-in JVM adapter with configured env/repo artifact paths; `Engine::new` remains adapter-free. Added the shaded `fixtures/jvm-plain` HTTP app (`/orders`, `/error`, `/health`) and a gated Engine e2e that builds it with Maven, starts it with the pinned OTel agent and extension, reads method/source/frame/error evidence, and observes the `engine-jvm` handshake and `attached` capability. The e2e skipped cleanly without JDK/Maven/artifact env and was run locally with JDK 21/Maven/agent. This e2e exposed that the Task 7 Java tests had masked missing helper injection (extension classes were on the test app classpath); the extension now explicitly injects its advice helpers via `getAdditionalHelperClassNames`, Task 7 tests use a fixture classpath without extension classes, and non-application frames keep their own file names instead of synthetic project paths. Tests: 4 adapter unit tests, 4 Maven extension tests (now against the real injection path), 1 gated Engine e2e, existing no-adapter/FakeAdapter tests; full workspace gates, desktop check, 98 UI tests, lint and build pass. Commit `feat: add the framework-independent JVM runtime adapter`.

### Task 9: Optional Spring Boot enrichment and Spring + React fixture

**Files:**
- Create: `crates/adapters/src/spring.rs`, `fixtures/web-spring/{pom.xml,README.md,src/main/java/...,web/...}`; modify adapter registry/tests, CI cache/setup
- Test: adapter detection/map/capability with/without Spring; fixture build; gated onboarding data test

**Interfaces:**
- `SpringBootAdapter` (registered separately) detects Spring Boot and maps HTTP server/method steps with route/controller/data-access enrichment from observed OTel/agent attributes and static evidence; it never creates Steps for static facts. With it removed, the JVM adapter + OTel path still shows controller/service/SQL/response steps and UCM/search/read unchanged.
- `fixtures/web-spring`: Spring Boot 4.2.1 + React/Vite frontend, H2/JDBC SQL, an external HTTP call, source maps; starts as one confirmed Maven/JVM plan through the JVM adapter and has a React control from Task 10. Build/test gated on JDK 21/Maven; CI configures both and the pinned OTel agent.
- Capability readout reports Spring enrichment separately from the JVM adapter; removing it is tested.

- [x] **Step 1: Write failing adapter tests** for Spring detection/mapping/removal and a fixture metadata test for React+Spring+JDBC+external call.
- [x] **Step 2: Run; expect missing Spring adapter/fixture.**
- [x] **Step 3: Implement Spring mapping, fixture, build wiring and CI setup; keep Spring mapping out of the JVM adapter.**
- [x] **Step 4: Build the fixture and run gated adapter/fixture checks; verify JVM-only and JVM+Spring paths.**
- [x] **Step 5: Commit** — `feat: add optional Spring Boot enrichment and Spring+React fixture`.

**Task 9 result (2026-12-19):** Added the optional `SpringBootAdapter`, registered separately from the JVM adapter. It detects the Spring Boot POM marker, enriches observed HTTP server Steps from `http.route`, method Steps from controller/service/repository/component annotations and class/method mapping annotations (component, route, handler) and database Steps with `spring.data_access`; it never creates Steps or plans and reports a separate capability. Added `fixtures/web-spring` (Spring Boot 4.2.1, Java 21, H2/JDBC, actuator, `ExternalClient` using `java.net.http`, React 19/Vite frontend with source maps and committed static build) and its metadata test. The fixture builds as one Maven jar and the JVM adapter plans it with `/actuator/health` readiness and `SERVER_PORT`. The Spring fixture's full onboarding and JVM-only removal paths are exercised in Task 10; the 4 Spring adapter unit/meta tests and build pass.

### Task 10: React component/handler mapping and onboarding acceptance

**Files:**
- Create: `agents/browser/react.js`, `crates/adapters/src/react.rs`; modify `adapter-api` browser script/injection, gateway preview script config/injection, recorder adapter loader, `crates/engine` session start, UI capability/Story labels, fixture React app; tests
- Test: React mapping unit/browser tests; React adapter removed (generic recorder still works); full Spring+React onboarding e2e (gated) and UI Story labels

**Interfaces:**
- `ReactAdapter` implements `BrowserAdapter`: detect React (`package.json` react/react-dom), provide the versioned React script, and map captured UI Steps to component name, handler symbol/source, and mixed component/library stack; source resolution `mapped`/`inferred`/`unknown` as appropriate, with library frames collapsed in the Story and raw frames retained. The generic recorder continues to work without it; the adapter never changes app behavior/data.
- Gateway preview injection appends registered adapter scripts after the generic recorder and exposes their version/IDs in capability/recorder config; the extension is removable. The `fixtures/web-spring` React control produces a Story with UI→network→controller→service→SQL→external-call→response, every Step direct/mapped/inferred/unknown with provenance, source links, UCM links, raw evidence and drift behavior.
- Onboarding acceptance: one confirmed Maven/JVM plan starts the fixture, the embedded preview is usable, a click yields the complete Story on the Spring+React fixture with the JVM+Spring+React built-ins; the same fixture with Spring/React adapters removed still launches/records generic evidence and keeps code understanding/search working.

- [x] **Step 1: Write failing React mapping and injection tests**, plus the gated onboarding e2e that asserts the full ordered Story and provenance, and the adapter-removed generic-recorder test.
- [x] **Step 2: Run; expect missing script/adapter/injection.**
- [x] **Step 3: Implement the React script/adapter, script injection, mapping and onboarding fixture wiring.**
- [x] **Step 4: Run gated onboarding + React-removed + M0–M2 browser suites.**
- [x] **Step 5: Commit** — `feat: map React components and prove the Spring+React onboarding flow`.

**Task 10 result (2026-12-19):** Added `ReactAdapter` (nested `web/package.json` detection, static script, unique-handler inferred source with generated-bundle preference, ambiguity left unknown), `agents/browser/react.js` (fiber/props component stack and handler name, never changes app behavior), the generic recorder adapter hook, ActionStarted attribute carriage through evidence/assembler, browser-Step adapter mapping in the assembler, gateway adapter-script injection with IDs/versions in the recorder config, Engine start-session script injection and `browser_adapters` capability, and UI React labels in the Story plus browser adapters in the capability badge. The gated onboarding e2e starts the Spring+React fixture through the JVM adapter plan, drives the React control with Playwright, and asserts one ordered Story: React click (App / loadOrders, inferred `web/src/App.tsx`), browser fetch, controller (Spring component/route), service, repository, H2 SQL (data access), external `192.0.2.1` Step, and HTTP server/response. A second gated JVM-only e2e (Spring/React adapters removed) asserts the generic recorder and JVM/OTel path still record the browser click, controller/service/SQL/external Steps without Spring/React attributes, and that `read_source` and literal search still find the React source. Tasks 9 and 10 were delivered in one commit because the shared fixture and onboarding acceptance span both; tests: 4 Spring, 3 React, gateway script injection, 2 gated onboarding/removal e2es (run locally with JDK 21/Maven/Node/Playwright/OTel agent), 100 UI tests, full workspace gates, desktop check, lint/build. Commit `feat: add Spring Boot enrichment and React onboarding mapping`.

### Task 11: External/cloud calls, contract suite, overhead, docs and final review

**Files:**
- Modify: evidence stage mapping for external/cloud spans, adapter contract tests, `crates/adapters` tests, fixtures READMEs, root README, `ui/README.md`, spec M3 status/boundaries, research note, this plan, CI (JDK 21, Maven, pinned OTel agent, Playwright), new `agents/jvm/README.md`
- Add: overhead benchmark for the JVM fixture (with/without extension, caps) and `crates/adapters` contract suite; tests for external-call Step and Spring/React/JVM removals

**Interfaces:**
- HTTP client spans to non-application/unknown external hosts map to `Stage::External`; spans with cloud semantic attributes map to `StepKind::CloudCall`/`Stage::Cloud`; messaging/cache/log spans map to their Task 2 kinds. URL/host metadata and source/provenance are preserved; application-internal clients remain Network. The Spring+React fixture's external call is a visible Step.
- The adapter contract suite runs every built-in adapter against a shared detect/plan/instrument/map/capability test harness, with a zero-adapter core test and removal tests for Spring, React and JVM. JVM overhead is measured on the fixture (startup and per-request, with caps/filters) and published; the default configuration stays within the recorded budget or reduces depth and reports it.
- Docs/status record M3 as pending review until the final fresh-context whole-branch review; CI installs JDK 21/Maven/OTel agent and runs gated JVM/Spring/React tests while core/UI/M0–M2 tests remain Java-free. Final gates: fmt, clippy, workspace tests, desktop check, UI tests/lint/build, gated JVM/Spring/React e2e and the onboarding acceptance. Then one fresh-context final whole-branch review; fix every Important finding; no second review.

- [x] **Step 1: Write failing external-stage, contract/removal and overhead tests; record the baseline/budget.**
- [x] **Step 2: Implement external/cloud mapping, shared contract suite, benchmark and CI/docs updates.**
- [x] **Step 3: Run the full gate matrix including gated JVM/Spring/React/onboarding suites; record results in the plan/status.**
- [x] **Step 4: Commit** — `test: prove M3 evidence and adapter acceptance` (status still pending review).
- [x] **Step 5: Run the single whole-branch review with Alibaba's `open-code-review` (OCR) as instructed by the user; fix every Critical/High/Important finding; update the review record; no second review.** Commit the fixes.

**Final OCR review record (2026-12-19):** Invocation: `ocr review --audience agent --from 845753a --to HEAD --output <tmp> --exclude '<generated assets, lockfiles>' --background '<M3 product/security context>'`. Native OCR ran with the user-supplied DeepSeek provider (OCR's built-in `deepseek` adapter) after the initial run reported no configured LLM endpoint; the user was asked before any mode change. OCR reported 61 files selected, 163 findings (12 high, 67 medium, 84 low), and **partial completion**: 9 of 61 selected items failed (tool-call/parse and file-read errors) and the desktop/adapters/evidence/UI groups hit the round limit. No second review was run; this record is the single final M3 review. High findings fixed: (1) removed the gRPC header debug print that leaked bearer tokens; (2) the JVM hello validates a loopback endpoint before attaching its token, escapes control characters, uses a shared no-redirect client; (3) source paths cannot escape the JVM source root; (4) the span budget no longer consumes slots for dropped spans, the tracer is resolved lazily, the scope closes before span end, method-cap races are bounded, and the default span cap is 50k (lifetime cap documented); (5) `RawEvidence::bounded` bounds the complete serialized record, not the payload alone; (6) the recorder has an install sentinel, clears its values poll on pagehide, guards XHR spans without ids, and bounds captured text; (7) CI requires the prepared artifacts/Playwright and fails instead of skipping gated tests; (8) inferred browser→server links are terminal once written (the remaining cross-batch rescan is accepted below); (9) jar artifact/version values are path-safe; (10) Spring source lookup uses only the indexed project inventory; (11) XHR null spans are not emitted; (12) action merge preserves the earliest start and timestamp fields covered by the Task 4 merge contract (the browser UI action intentionally continues to `Running` until its own end). Important medium fixes: actuator-gated Spring readiness, safe `read_payload` hashes, loopback host normalization, cloud attributes no longer override HTTP server spans, resource/frame/service/symbol/label redaction, consistent captured-value size/truncation metadata, Maven wrapper SHA-256 pin, UI toggle operation guard and the SourceRef type/build fixes. Accepted non-blocking items: the browser Action remaining `Running` until ActionEnded (by design/tested); the combined detection fingerprint assigned to candidates (Task 1 contract/tested); legacy default-field tests; the inferred-link full re-scan (terminal once linked); per-process lifetime span cap; and the remaining medium/low performance/style findings (including generated-bundle/large-body allocation, UI payload-state retention, and unexercised timeout branches), recorded here rather than fixed. OCR coverage was partial as reported by OCR itself; no second review was run. M3 is complete with these accepted limitations; M4/M5 remain.

**Task 11 result (2026-12-19, review pending):** External/cloud mapping was already implemented in normalization (external host → `Stage::External`, `cloud.*` → `CloudCall`/`Cloud`, cache/messaging/log kinds) and is covered by the normalization test and the onboarding external Step (`192.0.2.1`). Added the shared built-in adapter contract suite (`crates/adapters/tests/contract.rs`: runtime detect/plan/instrument/map/capability, browser detect/script/map/capability, every built-in, removal of Spring/React/JVM and the zero-adapter registry) and a JVM overhead benchmark. Benchmark (`scripts/bench-jvm-overhead.sh`, jvm-plain, 50 warmed `/orders` requests, traces exporter off): baseline startup 94 ms / 2895 µs per request; OTel agent 1364 ms / 2805 µs; agent+extension 1412 ms / 3176 µs (+48 ms startup, +371 µs ≈ +13% per request); capped depth 1398 ms / 3244 µs. Recorded budget: extension startup ≤250 ms and ≤20% per-request overhead over agent-only; the default caps stay enabled and the shallow fixture shows no cap benefit. CI now installs JDK 21/Maven, prepares/builds/tests the JVM extension, builds the web-spring React fixture, installs Playwright and runs the gated JVM and Spring/React suites; core/UI tests remain Java-free. Docs updated: root README M3 section, spec M3 boundaries, research note, UI README. Full gate matrix run: Java extension Maven tests (4), Rust workspace with the gated JVM/Spring/React tests enabled (passing), adapter contract suite, fmt, clippy, desktop check, 100 UI tests, lint and build. M3 remains pending the single OCR review; no second review will be run.

## Final Review Gate

After Task 11, run one whole-branch review of the complete M3 range against this plan and the spec using Alibaba's `open-code-review` (OCR), as the user instructed in round 55 (the single fresh-context review gate is replaced by that OCR review). Fix every Critical/High/Important finding before starting M4, and do not run a second review after fixes. Record the OCR invocation/range, findings/fixes, acceptance/test results, accepted non-blocking limitations and the no-second-review confirmation here. If OCR credentials are unavailable, follow the skill's credential rule and do not silently switch review modes.

**Review result (pending):** to be completed after implementation.
