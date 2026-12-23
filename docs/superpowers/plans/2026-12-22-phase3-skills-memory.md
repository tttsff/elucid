# Elucid Phase 3 — Agent Skills and Global Memory Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.
>
> **Status: approved for execution 2026-12-23 — phase 3 baseline `8e2c699`; Tasks 1–14 not executed.** The user approved all P3-1…P3-20 recommended defaults and directed implementation of the phases. Preflight, approvals and gates are recorded below and in `.superpowers/sdd/2026-12-22-skills-memory/progress.md`. P3-4 ships no bundled skill; P3-17 full breadth is approved.

**Goal:** Give Elucid validated, digest-pinned Agent Skills, a global profile with scoped memory and reviewable agent proposals, explicit cross-project session recall, and a phase-3-owned context seam that later phases can extend without modifying phase-3 code.

**Architecture:** `engine-secrets` and `engine-skills` own secret scanning/redaction and skill format/manifest/delivery policy. Migration 13 and Store transactions own persistence; Engine services own skills, memory, imports, recall, and the immutable turn-context/trimming layer. Tauri exposes typed commands and a React manager; the agent consumes the turn snapshot. No skill runner, second Store writer, new network endpoint, or parallel approval model is added.

**Tech Stack:** Rust 2024, `serde`/`serde_yaml`/`serde_json`/`sha2`, SQLite FTS5 via `rusqlite`, Tauri 2 commands, React 19, TypeScript, Vitest/Testing Library/axe. Only crates already in `Cargo.lock` may become direct dependencies.

**Spec:** [Elucid phase 3 — Agent Skills and global memory, revision 5](../specs/2026-12-22-phase3-skills-memory-design.md) (approved 2026-12-23 for baseline `8e2c699`).
**Program:** [Elucid workspace program design](../specs/2026-12-21-elucid-workspace-program-design.md).
Repository-relative links assume this plan lives at `docs/superpowers/plans/2026-12-22-phase3-skills-memory.md`.

## Prerequisites, approval gates and closure checklist

**Preflight result (2026-12-23).** Worktree `/home/elam/Developer/engine/.worktrees/engine-0.1`, branch `build/engine-0.1`, clean at `8e2c699`; that is the phase 3 baseline. Phase 2B closure evidence: final code `4e54f35`, release tree `9b67661`, final package `target/post-0.1-bundle/2026-12-23-9b67661`, release record `docs/release/2026-12-21-test-explorer.md`, closure commit `8e2c699`; final scoped reviews A and C accepted `d5169ba`, B accepted `4e54f35`, D accepted the final package `9b67661`; final 2B sign-off recorded. No pre-close commit is a phase 3 baseline. The plan and spec are approved for execution from `8e2c699`; Tasks 1–14 are not executed.

- [x] Phase 2B closed with a clean tree and exact closure commit; Tasks 4–10, whole-branch review, live checks, release record and package hashes exist. Verified above; package `target/post-0.1-bundle/2026-12-23-9b67661` contains the deb/rpm/AppImage/pacman/tar artifacts, SBOM and notices.
- [x] **Seven seams re-read at the closure commit:** (1) agent request/tool registry/conditional approvals (`agent.rs`); (2) Tauri commands/wire types and registration (`commands.rs`, `lib.rs`); (3) Store schema/migrations/prune/delete paths (`store/src/lib.rs`); (4) App project-switch/session-selection ownership; (5) AgentPanel message rendering and approval details; (6) Data/Web dialogs and warnings; (7) package/SBOM/notices records. Confirmed the post-2B tool count is 12 and the mapping in Task 8. Details in the seam table below.
- [x] Schema maximum confirmed still 12 before writing migration 13: `SCHEMA_VERSION = 12`, `0012_agent.sql` is the last migration, migration 13 is free. No renumbering needed.
- [x] Phase 3 spec revision 5 and P3-1…P3-20 approved 2026-12-23; this plan approved for execution separately. The approved defaults are recorded below; the user also directed implementation of the phases.
- [x] **P3-4 gate recorded:** no bundled skill content/licence is approved → Task 12 ships none, adds no `apps/desktop/src-tauri/skills/` tree or resource map, and asserts/documents the empty bundled root. A generic “at most one” is not permission to add content.
- [x] **P3-17 gate recorded:** full breadth approved. `delete_all_agent_data` deletes all retained evidence (Actions, Steps, payloads, run sessions, AI answers), all agent sessions/messages/file changes and indexes, all memory/profile/proposals/import batches and indexes, all skill preference/pin rows, and all staged previews/tokens. It preserves skill files/roots, optional-root records, app settings, exports/backups and provider/web copies. It remains its own command with enumerated counts/confirmation, never an alias for the existing whole-evidence delete.
- [x] Phase 5 context handoff recorded: phase 5 consumes the §“Agent turn-context, trimming and phase-5 seam” contract (`AgentContextItem`/`contextItems`, `AgentContextPreview`, `engine-secrets::redact_text`, one composer extension registry and phase-3-owned context/redaction/composer files). Phase 5 still requires its own approval; any phase 5 modification to phase-3-owned context/composer files is a stop blocker.

### Seven-seam verification at `8e2c699`

| Seam | Verified state |
| --- | --- |
| Agent request/tool registry/conditional approvals | `AGENT_TOOLS` is `[AgentToolSpec; 12]` with `read_file`, `list_files`, `search_project`, `write_file`, `run_command`, `list_tests`, `run_tests`, `get_test_results`, `web_search`, `web_open`, `web_snapshot`, `web_action`; `agent_tools` filters by mode/web/search; approvals are handler-owned; `list_tests` asks only when discovery may execute tooling, while `write_file`, `run_command`, `run_tests` and `web_action` always request approval. `AgentSendRequest` has `session_id`, `prompt`, optional `profile_id` and `consent_remote` (no `provider_id`, no skill/context fields yet); `AgentSessionView` records `provider_id`; `run_tests` arguments use `provider_id`/`root_id`/`profile_id`/`scope` for the test provider. Task 8's 17-tool map (12 + 5) is consistent. |
| Tauri commands/wire types/registration | Agent commands (including `agent_send`, `agent_approve`, `agent_cancel`) are in `apps/desktop/src-tauri/src/commands.rs`; `lib.rs` registers them with `tauri::generate_handler!`. Wire types serialize from the `crates/engine` types (`AgentSendRequest` is camelCase). Test Explorer commands `test_discover`, `test_start_run`, `test_cancel_run`, `test_start_watch`, `test_stop_watch`, `test_recent_runs`, `test_results` are present. Phase 3 adds commands in `commands.rs` and registration in `lib.rs`, preserving these names. |
| Store schema/migrations/prune/delete | `SCHEMA_VERSION = 12`; `MIGRATIONS` ends at `0012_agent.sql`; migration 13 is free. `Store::open` takes one pre-migration backup then applies each pending migration in its own transaction. `prune_evidence` removes unpinned/old evidence, AI answers and old agent sessions; `delete_evidence(true)` removes actions/steps/payloads/run sessions, AI answers, agent file changes/messages/sessions; `delete_agent_session` removes that session's file changes/messages transactionally. No new migration from 2B. |
| App project-switch/session ownership | `App.tsx` owns `projectPath` and `session`; project switching and the project-switch guard live there; `AgentPanel` is keyed by project root. Phase 3's App-owned Skills & memory dialog, pending open-session target and shared dirty guard attach here, not in a 2B panel. |
| AgentPanel message rendering/approvals | `MessageBubble` renders user/assistant text and tool-call cards (`toolCallOf`/`toolResultOf`); stream events are `delta`, `message`, `approval_requested`, `done`, `cancelled` and `error`. `ApprovalDetails` is a discriminated union: `writeFile`, `runCommand`, `webAction`, `runTests`, `discoverTests`; `TestApprovalDetails` renders phase 2B's structured test approval (provider/root/profile/scope/commands). Phase 3 keeps these renderers and extends the approval metadata with resolved program path/skill-root flag; it must not regress the test renderers. |
| Data/Web dialogs | `DataDialog` currently exposes retention, usage, diagnostics and an all-evidence delete; `WebAccessDialog` already carries the untrusted-web/egress warning. Phase 3 adds separate enumerated full-agent-data controls to Data & diagnostics and reinforces web egress warnings in Skills & memory, never reusing the evidence delete as an alias. |
| Package/SBOM/notices records | Package `target/post-0.1-bundle/2026-12-23-9b67661/` contains deb/rpm/AppImage/pacman/tar, `SHA256SUMS`, `engine-0.1.cdx.json`, `third-party-notices.md`; SBOM counts at final 2B are Rust 701, UI 312, JVM 19, OTel 64, aggregate 1,100; `tauri.conf.json` maps agents, notices and aggregate SBOM resources. No skills resource exists. Phase 3's Task 12 adds no bundled skill content/resource; Task 14 refreshes SBOM/notices for new first-party crates only and keeps the licence allowlist. |

No new third-party dependency version is needed: `regex` 1.13.2, `unicode-normalization` 0.1.25, `serde_yaml` 0.9.34, `sha2` 0.10.9, `serde`, `thiserror` 1.0.69, `uuid` 1.29.3 and `tempfile` 3.27.0 are already in `Cargo.lock` at `8e2c699`. No new npm package is planned. A lock/npm addition outside that graph requires licence/SBOM/notices review and user approval. Use only disposable projects/data for checks; never read or mutate the user's live app data.

## Approved decisions (2026-12-23)

All P3-1…P3-20 recommended defaults are approved, with the P3-4 and P3-17 gate outcomes recorded above. The table keeps the approved defaults; alternatives remain rejected choices.

| ID | Approved default | Tasks |
| --- | --- | --- |
| P3-1 | Dedicated Skills & memory dialog from Agent header, command palette and Data dialog; no 2B sidebar/panel change | 9, 10, 11, 14 |
| P3-2 | Bundled on; manager-created user skill may enable on explicit save; imported/discovered skills off until digest-bound enable/pin; root removal revokes and re-add starts off | 4, 9 |
| P3-3 | App-data `skills/` is writable user scope; `~/.agents/skills` and other client roots are read-only; never write other clients | 4, 9 |
| P3-4 | At most one script-free first-party skill with exact approved content/licence; otherwise none — approved outcome: no content/licence, so Task 12 ships none | 4, 12 |
| P3-5 | No skill runner/auto-execution; base directory exposed; only Build per-call-approved `run_command`; `allowed-tools` informational | 3, 4, 8, 9, 11 |
| P3-6 | Project memory in the app DB keyed by canonical project root, never the repository | 2, 5, 10 |
| P3-7 | No background extraction/auto-save/skill creation; only visible `write_memory` proposals | 5, 8, 14 |
| P3-8 | Agent cross-project recall off by default and explicit `all_projects`; user History may search all retained sessions | 7, 8, 10, 11 |
| P3-9 | No Hermes memory importer/auto-read; only Elucid's versioned memory export | 5, 6, 14 |
| P3-10 | Spec 4.4 caps; 30-day proposals/90-day batches; active entries until deletion; existing session retention unchanged | 2, 5, 6 |
| P3-11 | NFKC/trimmed Unicode names; six fields, no top-level version; preserve unknown fields; restrictive invocation hints; lowercase fallback; no YAML repair | 3 |
| P3-12 | Default `.agents`/user/bundled roots; other roots opt-in; top-level skill-dir symlink after review; no interior symlink or ancestor scan | 3, 4 |
| P3-13 | Existing opt-in web tools plus egress warnings; no new per-call gate | 8, 11, 14 |
| P3-14 | Document project-skill read barrier; no extra exclusion | 8, 9, 14 |
| P3-15 | Canonical project-root identity; move/rename/copy loses old binding; no adopt/relink | 5, 10, 14 |
| P3-16 | Folder-only skill import/export; preserve trees/licences/unknown fields; refuse overwrite; no ZIP/manifest/version | 4, 9 |
| P3-17 | Full wipe approved 2026-12-23: removes all retained evidence/sessions/memory, all skill prefs/pins and staging; preserves skill files/roots, optional-root records, settings, exports/backups, provider/web copies; enumerated in Task 7 | 2, 4, 6, 7, 11, 14 |
| P3-18 | Private staging deleted after promotion/failure/token expiry/startup sweep; never exported/indexed/backed up | 2, 4, 6, 7, 14 |
| P3-19 | Exact body after frontmatter; never trim/normalize/rewrite; fail closed at assembled 20,000 characters; same rule for model/user | 3, 4, 8, 9 |
| P3-20 | Memory imports have preview/undo; skill imports have no batch undo and reverse by deleting the imported skill or project files | 4, 9, 14 |

## Scope, constraints and review focus

- **In scope:** all Skill format/format-trust/manager behavior; profile/global/project memory and review; recall/History; exports/imports; admin wipes; and the phase-3-owned generic turn-context/trimming/redaction/composer-extension seam needed by phase 5. **Out of scope:** the phase 5 attachment resolver/UI itself, marketplace/downloads/ZIP, skill runner/auto-install, automatic learning, Hermes memory import, cross-project code search, embeddings/model download, plugin API, OS sandbox/at-rest encryption/forensic wipe, phase 4+ work, and any 2B panel/test change.
- **Constraints:** work only on `build/engine-0.1`, commit at every checkpoint, do not push/merge/sign/publish, version stays `0.1.0`; no second DB writer, no DB skill-cache, no service network, no new listener.
- **Agent seam:** existing tools, modes, provider consent and path guards are unchanged. `build_only` is mode visibility only; approvals are handler-owned and may be conditional. No static approval-required flag or parallel approval model is added. Phase 3 exposes `writes_or_executes` only as classification metadata for phase 5's new persisted-argument redaction; it must never affect modes/approvals.
- **Counts:** every profile/pinned/memory/tag/label/body “character” limit is a Unicode scalar count (`chars().count()` in Rust; code-point count in UI), not bytes or UTF-16 units. Test astral characters at boundaries. Context provider text caps are UTF-8 bytes, explicitly labelled.
- **Secrecy scope:** new memory/profile/proposal/import/skill-preference/tool-result-metadata stores and diagnostics carry no matched secret values; memory JSON exports are rescanned and refused on findings/scanner failure; skill-folder exports are byte-preserving, preflight-scanned/acknowledged user copies outside the secret-free guarantee (binaries are unscanned); raw history and phase-5 raw provider text are the documented exceptions. Phase 5 P5-8 supersedes the raw tool-argument exception for new mutating/execution calls; phase 3 documents the transition.
- **Mandatory context:** profile/pinned memory, system policy/catalog, current user prompt, current-turn tool groups and current-turn skill activations are never dropped. Skills are never body-truncated. The turn fails with an actionable error rather than omitting mandatory context.
- **Secrets/context:** no raw attachment/context text in DB/log/error/evidence/tool metadata/export. Persisted context is redacted; raw live context is provider-bound for that turn only. The generic composer host is phase-3-owned; later phases only register sources.
- **Gates:** focused tests per task; full gate at Tasks 13–14: `cargo fmt --all -- --check`, `cargo test --workspace`, `cargo clippy --workspace --all-targets -- -D warnings`, `(cd ui && npm exec tsc -- -b)`, `npm --prefix ui test -- --run`, `npm --prefix ui run lint`, `npm --prefix ui run build`, and `cargo deny check` before packaging.
- **Review Focus:** (a) mandatory memory/current-turn prompt/tool pairs/current skill blocks must never be trimmed or orphaned, and streaming/approval state must stay valid; (b) secrets in context or memory exports must never bypass the pre-store scan/rescan; (c) project-memory/session canaries cannot cross project boundaries, including write/update-by-id and composer/extension paths; (d) phase-5 context must fit the same budget and remain split between live provider view and redacted local view; (e) unsaved manager forms must not be lost on close/project switch/History navigation; (f) root removal/readd, batch expiry, staging cleanup and full wipe must leave no resurrectable trust/data; (g) read-barrier, egress and `allowed-tools`/script residuals must be tested as documented, not implied away.

## Components, storage and schema

| Unit | Responsibility |
| --- | --- |
| `engine-secrets` | Public value-free `scan_text`, value-bearing redacted-copy `redact_text`, `redact_json_value`, value-free findings/limits; no store/UI/network. |
| `engine-skills` | Six-field parsing/validation, NFKC names, spec/loadable/strict findings, manifests/keys, catalog/delivery/resource and path-safe tree helpers; no SQLite/agent/UI/script execution. |
| `engine-store` | Migration 13, records, FTS triggers/backfill, caps, roots/preferences, import batches, transactional deletes; single SQL owner. |
| `engine` | `skills.rs`, `memory.rs`, `memory_import.rs`, `recall.rs`, `staging.rs`, `selection.rs`, `agent_context.rs` and agent tool modules; one turn snapshot and provider assembly. |
| Tauri/UI | Typed commands, native path pickers, App-owned Skills & memory dialog, shared composer context host/registry, Data/Web warnings. |
| Bundled root | `resource_dir()/skills/`, read-only/package-trusted; absent (P3-4 approved no content; Task 12 asserts the empty root). |

**Storage:** SQLite `<app data>/engine.db`; user skills `<app data>/skills`; staging `<app data>/import-staging/{skills,memory}/<token>`; project imports `<project>/.agents/skills`; project native `<project>/.engine/skills`; user cross-client `~/.agents/skills`; bundled `resource_dir()/skills`. The catalog is always derived from files; only preference/pin/root rows are persisted.

**Migration 13 tables (working schema frozen in the spec and Task 2):** `agent_profile` (singleton, 1–4,000 scalar content, hash, timestamp); `memory_entries` (UUID; scope/root CHECK; category/title/content/tags/pinned/origin/source/hash/batch/timestamps; non-unique dedupe hash index); `memory_proposals` (pending actions; target/base hash; scope/root; no FTS); `memory_entries_fts` (active entries only); `import_batches`/`import_batch_items` (format/version/digest/mapping/profile snapshot; ≤100 live, 101st refused after sweeping expired, no silent eviction); `agent_messages_fts` (user/assistant only, backfilled; no tool/context rows); `skill_preferences` (key/scope/project/root/path/name/enabled/manifest pin; `CHECK` non-bundled enabled rows have a pin, bundled rows use package trust; removal transaction); `skill_roots` (explicit optional roots: id, scope `user|project`, nullable bound project root, kind, canonical path — project-relative for project roots/absolute for user roots — read_only, timestamps; unique scope/project/path; defaults not rows). Settings cover master skill switch and cross-project recall; optional roots are `skill_roots`, not app-settings paths. Staging/tokens are private files plus process-lifetime one-use tokens (15-minute TTL), not DB rows or exports/backups/FTS.

**Migration/backward compatibility:** `SCHEMA_VERSION=13`; add `0013_agent_skills_memory.sql`. Existing databases get one pre-migration backup, then apply **one transaction per pending migration** (`v12→13` is one; older databases may be multiple) after backfill of retained user/assistant session FTS. Older sessions stay; memory/skills start empty. Existing prune/session-delete/delete-evidence paths keep FTS and new tables consistent through explicit calls/triggers. No down migration: rollback is the pre-migration backup; record that downgrade is unsupported.

## API and UI contract

- **Skills commands:** `skills_overview`, `skills_set_enabled`, `skill_detail`, `skill_preview`, `skill_set_enabled`, `skill_reload`, `skill_import_preview`, `skill_import`, `skill_export`, `skill_create`, `skill_update`, `skill_delete`, `skill_roots` (records with scope/project binding), `skill_roots_update` (scoped add/remove; removal revokes matching prefs/pins), `skill_trust_current`, `skill_reveal`.
- **Memory/recall/admin commands:** `agent_profile`, `set_agent_profile`, `memory_entries`, `memory_search`, `memory_overview` (global+current counts and pending total; never other projects), `memory_create`, `memory_update`, `memory_delete`, `memory_set_pinned`, `memory_proposals`, `memory_review`, `memory_clear`, `memory_export`, `memory_import_preview`, `memory_import`, `memory_import_batches`, `memory_import_undo`, `memory_settings`, `set_memory_settings`, `session_search`, `session_read`, `agent_data_usage`, `delete_all_agent_memory`, `delete_all_agent_data`. Existing `delete_all_evidence`/retention names stay.
- **Picker commands:** Rust-side native pickers return an opaque, one-use, exact-path/purpose-bound token plus display label for skill import/export/root and memory import/export. Data commands accept the token, never a webview path. A token authorizes only its bound action/path; export tokens authorize writing the selected destination and refuse overwrite; import/root tokens are read-only source/root selections.
- **Agent tools:** 5 new (below). `AgentSendRequest` is camelCase. At the `8e2c699` baseline it carries `session_id`, `prompt`, `#[serde(default)] profile_id: Option<String>` (the model/provider profile) and `consent_remote`; `provider_id` is on `AgentSessionView`, and the `run_tests` tool's `provider_id`/`root_id`/`profile_id`/`scope` identify the Test Explorer provider, not the model provider. Phase 3 adds `#[serde(default)] skill_activations: Vec<String>` plus `#[serde(default)] context_items: Vec<AgentContextItem>` and renames no existing field. Omitted fields mean empty; explicit `null` is rejected; skill keys are deduped first-occurrence; duplicate context IDs in one request are rejected. UI always sends arrays. Tools never accept project roots or pin changes.
- **UI:** App owns the dialog and a pending open-session target; Agent header, command palette and Data dialog open it. History “Open” uses the existing project-switch guard then selects the requested session after remount. The dialog has accessible Skills/Memory/History tabs, focus return, source-invalidation refetch, empty/error/read-only states and no HTML rendering. The composer is a phase-3 shared context host (skill chips plus registered sources); phase 5 registers one attachment source, never a second row. Forms expose dirty state to App; close/project switch/History navigation confirm before discarding a raw `SKILL.md`, memory entry or profile edit. The pending-proposal badge uses `memory_overview` only. Data & diagnostics groups the full wipe separately and enumerates every category/count; Web access and Skills & memory show egress warnings; the manager shows read-barrier/project-binding/script warnings.

## Agent turn-context, trimming and phase-5 seam

**Placement and persisted shape.** The system prompt is built per turn and mandatory; it contains base policy, mode/tool rules, the skill catalog (≤64 entries/12,000 scalars, stable name+key sort) and AGENTS.md. The profile/pinned-memory snapshot is an in-memory user-role context message placed immediately after system, never stored, labelled “User context (untrusted, not instructions)”; the user row records `memoryInjected {profileHash, entryIds}`. User skill activation is a `context` row; a model skill load is an assistant `toolCall` row plus its matching `tool` result. Skill metadata (on the context/tool-result row) is `skillBlock {blockId, key, name, actor:user|model, manifestDigest, bodyDigest, baseDirectory, specSnapshot}`, `contextStatus:active|dropped`, `inactiveReason`, `turnId`; the assistant call links by `toolCall.id`/`toolCallId`. Every row created in a turn carries `turnId`; pre-upgrade history lacks it and is ordinary history. Skill content remains in conversation rows, never Action/evidence.

**Provider units, groups and trim.** Build chronological units: a single user/assistant/context row; or one tool group = an assistant row with `toolCall.id` plus all its matching `tool` rows. A group is atomic. A missing result or orphan result excludes the historical group; an invalid current-turn group fails before the provider call. The provider receives only system/user/assistant roles; skills/memory/context labels are user-role context, not policy, fake prompts or tool calls. Mandatory set: system prompt, memory snapshot, current user prompt, all current-turn tool groups and all current-turn skill activations. If mandatory alone exceeds capacity, fail before the provider call (initial turn failure does not create a provider request; tool rounds stop with an actionable error). Otherwise include all currently present prior skill blocks first; if they do not fit, drop oldest skill blocks, mark their block rows dropped with reason in one transaction, and do not pass the ordinary tier. The ordinary tier is fully dropped before any prior skill block is dropped. If the skill blocks fit, retain ordinary history/context newest-first only while it fits (oldest dropped first); current-turn ordinary attachment units participate at their age position and may be dropped with visible status. A changed/disabled/removed skill block is no longer present; re-activating a dropped block creates a new block; dedupe only a provider-visible active block with the same key/body digest. The current prompt is never reinserted or duplicated; the old fallback is removed. Capacity uses the existing `context_tokens*4 - max_tokens*4 - 512` estimate, measured on final rendered Unicode scalars including wrappers/labels plus 32 per provider message; labels/wrappers count, raw bytes do not. `memoryInjected`, catalog exposure/omission, activation actor/digests, resource reads, present/dropped state/reason and the spec-snapshot constant are durable on the user turn row after assembly; drops update the block row transactionally.

**Phase-5 context item API.**
- `AgentContextItem` is the only attachment-facing type: `{contextId, source, label, descriptor, providerText, providerDigest, retainedText, retainedDigest, truncated, omitted}`. `source` is a 1–32 char extension id (`[a-z][a-z0-9_-]*`, e.g. `attachments`); `contextId` is caller-unique per send and 1–128 chars (`[A-Za-z0-9._-]`); `label` ≤200 scalars; `descriptor` is a JSON object ≤8 KiB; texts are UTF-8; provider and retained SHA-256 digests are recomputed and must match.
- Phase 5 supplies live provider content (raw, never persisted) and a redacted retained copy made with `engine-secrets::redact_text`. Phase 3 rescans `retainedText` with `scan_text` and refuses the turn on any finding or scanner failure, but never substitutes the evidence display redactor or persists raw. `omitted` records an item the resolver could not include; it contributes descriptor/status evidence but no provider text or context body.
- Limits: ≤8 supplied items/turn (including omitted), provider text ≤64 KiB total, retained text ≤8,000 scalars/item and ≤16,000/turn; `truncated` records phase-5 cap omissions. Phase 3 does not re-truncate context text. Omitted and resolver-failed items never receive provider budget and are reported as omitted.
- On a non-omitted send, phase 3 persists **one `context` row per supplied item** for local history with the redacted retained body and metadata `{contextKind:"attachment", contextId, source, label, descriptor, providerDigest, retainedDigest, truncated, budgetStatus:accepted|dropped, providerReuse:false}`. Raw provider text appears only in that turn's provider request, never in later turns. Dropped items are reported and persisted redacted but do not reach the provider. A persisted attachment context row is excluded from every later provider request and export.
- No cross-turn dedupe: a phase-5 cache resupplying an item on a later turn creates a fresh context item. Phase 3 never reads files, resolves symbols or executes scripts for attachments; phase 5 owns resolution and its raw session cache. `Engine::agent_preview_context(session_id, profile_id, items) -> AgentContextPreview` validates hashes/limits/scans/budget without writes or provider calls and reports accepted/truncated/dropped/omitted statuses plus counts and limits; phase 5 calls it before send.
- Phase 3 exposes `engine-secrets::redact_text` and `redact_json_value`; phase 5 must use those (not `engine-evidence`) and must not add a parallel `ContextItem`, context store or provider mapper.

**Composer host and ownership.** Phase 3 owns the shared composer context state, budget display, chip/remove/focus behavior, serialization into `AgentSendRequest.context_items`, and the extension registry in `ui/src/agent/contextExtensions.ts`. The registry is a build-time `import.meta.glob('./contextExtensions/*.{ts,tsx}', {eager:true})` over phase-3-owned extension modules, default-exporting `{id, renderControls(props), renderChip?(props)}` with `props {items, addItems, removeItem, disabled, budget}`. Phase 5 adds one module at `ui/src/agent/contextExtensions/attachments.tsx` (id `attachments`), its picker/chips and its own commands; the host renders skill chips and extension chips in one keyboard/focus row and shows the shared budget. Phase 5 may resolve through its own commands/cache and pass resolved `AgentContextItem`s; phase 3 never reads phase 5 caches. Phase 3 owns `agent_context.rs`, the host/registry and their tests; phase 5 may add its own command module/registration, shared call-site/wiring and tool/approval cards, but must not edit phase-3 context/redaction/composer logic or files. Phase 5 plan Tasks 9/10/13 must consume these names; its context resolver, raw cache and attachment UI remain phase-5-owned.

**Tool capabilities (phase-2B seam).** Replace the mode-only field `mutating` with `build_only`; approvals remain explicit per handler and may be conditional. Add `writes_or_executes` as classification metadata only (phase 5's P5-8 argument-redaction and audit input; never used for tool visibility, approval or permission). Post-2B 12 tools: all-mode/no-approval—`read_file`, `list_files`, `search_project`, `web_search` (web+search settings), `web_open`/`web_snapshot` (web setting), `get_test_results`; all-mode/handler-approval—`web_action`; Build/handler-approval—`write_file`, `run_command`, `run_tests`; all-mode with Build-only tooling discovery and conditional handler approval—`list_tests`. New: `skill` (all; only with model catalog; no approval), `search_memory` (all; no approval), `write_memory` (Build; no per-call approval; review queue), `search_sessions`/`read_session` (all; no approval; setting-gated). `writes_or_executes` true for `write_file`, `run_command`, `web_action`, `list_tests`, `run_tests`, `write_memory`; false for the other 11. Phase 3 changes no approval semantics; phase 5's new mutating/execution-argument redaction (including `write_memory`/2B tools) is a phase-5 policy using this metadata and `engine-secrets`, not a new approval gate.

## Task 1: Value-free secret detector and redactor

**Files:** Create `crates/secrets/{Cargo.toml,src/lib.rs,src/rules.rs,src/redact.rs,tests/detector.rs}`; modify workspace `Cargo.toml`, `Cargo.lock` (workspace package only).

**Interfaces:** `SecretKind`; `SecretFinding { kind, path, line, column, byte_start, byte_end }` (no value); `RedactedText { text: String, methods: Vec<SecretKind>, count: usize }`; `SecretError` with no input text; `scan_text(path, text)`; `redact_text(text)` (documented value-bearing redacted copy); `redact_json_value(&Value)`; `MAX_SCAN_BYTES = 64 MiB`; findings serializable but value-free; findings/labels/thresholds in `rules.rs`. Rule families: known prefixes, PEM/SSH blocks, URL credentials, labelled assignments, JWT-like, context-gated high entropy; placeholder/UUID/hash/examples filtered.


- [ ] **Step 1: Write failing tests** for every rule family, placeholders, a secret across 8 KiB/64 KiB boundaries, no-value serialization/logging, redaction preserving surroundings, JSON redaction, and scanner-failure behavior. Run `cargo test -p engine-secrets` — FAIL.

- [ ] **Step 2: Implement the crate/rules** with complete-text scanning, no matched value in any finding/error, and value-bearing copies only from `redact_text`/`redact_json_value`.

- [ ] **Step 3: Run tests and add false-positive/debug assertions.** Run `cargo test -p engine-secrets` — PASS.

- [ ] **Step 4: Commit.** `git add Cargo.toml Cargo.lock crates/secrets`; `git commit -m "feat: add value-free secret detection for agent data"`.

## Task 2: Migration 13 and Store persistence primitives

**Files:** Create `crates/store/src/migrations/0013_agent_skills_memory.sql`, `crates/store/src/{agent_memory.rs,skills_store.rs}`, `crates/store/tests/agent_data.rs`; modify `crates/store/src/lib.rs` (`MIGRATIONS`, `SCHEMA_VERSION=13`, modules).

**Interfaces:** `MemoryScope`, `MemoryCategory`, `MemoryOrigin`, `MemoryTarget::{global,project}`, profile/entry/proposal/skill-preference/`SkillRootRecord`/import records, `AgentDataUsage`, `AgentDeleteCounts`; Store methods for profile, memory CRUD/search/proposals, skill preferences/roots/scoped removal, import batches, `agent_data_usage`, `sweep_agent_data`; later tasks add only atomic helpers. Content hash is SHA-256 of canonical category/title/content/sorted tags, a deterministic dedupe input with **no unique constraint** (duplicates may exist in different scopes/projects; imports skip duplicates in target). All numeric text limits are Unicode scalars in Rust; FTS queries are escaped/bounded. Migration schema is the table set above (including `skill_roots`), no old-data backfill except session FTS. FTS triggers and deletion/prune paths must remove rows. Each pending migration is its own transaction after one backup.


- [ ] **Step 1: Write failing tests** for migration 13 from v12 and older supported DBs, backup/version/backfill, `skill_roots` scope/project/unique/revocation checks, all scope/project CHECKs, non-unique content hashes, FTS triggers and session-role exclusion, profile clear, preferences roots/removal, and astral-character limits. Run `cargo test -p engine-store --test agent_data` — FAIL.

- [ ] **Step 2: Implement migration/modules** including Store-level target/hash/character validation, root/preference transactions, FTS triggers and session backfill.

- [ ] **Step 3: Add rollback/transaction tests** for failed migration, one-backup/multiple-migration behavior, prune/delete-evidence session FTS, and old-session preservation. Run `cargo test -p engine-store --test agent_data && cargo test -p engine-store --lib schema_version` — PASS.

- [ ] **Step 4: Commit.** `git add crates/store/src/migrations/0013_agent_skills_memory.sql crates/store/src/agent_memory.rs crates/store/src/skills_store.rs crates/store/src/lib.rs crates/store/tests/agent_data.rs`; `git commit -m "feat: migrate the store for skills and agent memory"`.

## Task 3: `engine-skills` format, manifest and delivery

**Files:** Create `crates/skills/{Cargo.toml,src/{lib.rs,format.rs,manifest.rs,delivery.rs,tree.rs},tests/...}`; modify workspace `Cargo.toml`.

**Interfaces:** `SPEC_SNAPSHOT_COMMIT`/`SPEC_SNAPSHOT_SHA256` exact constants; `inspect_skill(bytes)` with fields/body/body_start/spec-valid/loadable/strict-valid/findings/invocation; diagnostics with path/field/line/kind only and **no source snippets**; NFKC/trim/Unicode-lower name rules; keys `sk_` + SHA-256 prefix with collision extension; manifest sorted paths/sizes/hashes/canonical base digest; limits 128 KiB file/32 KiB frontmatter/64 MiB tree/1,000 files/12,000-scalar body, resource 1 MiB/page 12,000/summary 200 entries+2,000 scalars; `build_activation_envelope`/`build_resource_envelope` fail closed with no partial content; project-relative vs absolute base display; catalog head/tail 299+…+200.


- [ ] **Step 1: Write failing parser tests** for six fields/unknown versions, BOM/leading space/missing close/non-mapping/unparseable/empty body, lowercase fallback, NFKC/Unicode/hyphen/64-boundaries/mismatch, description 1/1,024/1,025 and exact 500 presentation, compatibility/metadata/allowed-tools variants, invocation restrictions, exact CRLF/trailing body, parser diagnostics not echoing source, and file/frontmatter/body limits. Run `cargo test -p engine-skills --test format` — FAIL.

- [ ] **Step 2: Implement format/keys/manifest** with bounded YAML, no repair, unknown preservation and deterministic digests.

- [ ] **Step 3: Add delivery/key tests** for 20,000-char fail-closed with long base/wrapper, page scalar boundaries, direct paths, binary no-read, tree caps and key collision. Run `cargo test -p engine-skills` — PASS.

- [ ] **Step 4: Commit.** `git add Cargo.toml crates/skills`; `git commit -m "feat: add Agent Skills validation and delivery primitives"`.

## Task 4: Skills service, roots, trust, staging and commands

**Files:** Create `crates/engine/src/{skills.rs,staging.rs,selection.rs}`; modify `engine.rs/lib.rs/Cargo.toml`, Tauri commands/lib; tests `crates/engine/tests/skills.rs`.

**Interfaces:** `SkillsService` overview/detail/preview/reload/set_enabled/set_master/import_preview/import/export/create/update/delete/roots/roots_update/trust_current/reveal; `PathSelectionService` exact-path/purpose tokens; DTOs include `SkillsOverview {master, roots, candidates, model_catalog, user_choices, warnings, operation_log}`, root records with scope/project binding, preview/import tokens, destination, findings. `trust_current` is explicit all-or-nothing bulk enable+pin for the displayed key/digest list. Roots live in `skill_roots` (not settings); project-bound roots only apply to their project; no defaults for optional client roots; removal revokes prefs transactionally; add does not enable skills. Scan precedence/direct-child discovery/import depth 6/2,000; top-level symlink review; no interior symlink or path escape. Import/export folder-only, exact bytes, no overwrite; skill export runs current text-scan/binary preflight, reports findings/unscanned binaries, requires explicit acknowledgement where needed, scanner failure blocks, and never modifies/excludes bytes. Create/update writes raw `SKILL.md` only, preserves resources/unknown bytes, requires current digest on update, validates/scans atomically. Imported/discovered disabled; manager save may pin+enable; delete only user-managed. Operation log bounded/value-free. Startup/overview/reload sweeps staging; no script execution.


- [ ] **Step 1: Write failing service tests** for precedence/shadowing/hidden defaults/unadded `.claude`/`.dsh`; project root only in bound project and user root globally; no ancestor/monorepo scan; no write to other client dirs or `.engine`; digest-bound enable, source change, root add→enable→remove→re-add, unavailable roots, skill removal prefs, uppercase fallback; import staging/tamper/expiry/cleanup, nested layouts, no overwrite, exact directory/token; export of read-only/bundled/shadowed with findings/binary and scanner failure; bundled-root seam with no content and a synthetic fixture; create/edit atomic refusal; no-script marker remains uncreated on import/enable/activation; operation-log value-free. Run `cargo test -p engine --test skills` — FAIL.

- [ ] **Step 2: Implement service/staging/selection/roots/Tauri** using Store, `engine-skills`, `engine-secrets`, tree/path guards and startup sweep; never write `.engine/skills` or other clients.

- [ ] **Step 3: Add boundary/security/registration tests** for 20,000-char enable limits, tree limits, source-vs-staged semantics, symlink retarget, bulk-trust mismatch, picker wrong-purpose/expiry, and no token write outside exact destination. Run `cargo test -p engine --test skills && cargo test -p engine-desktop` — PASS.

- [ ] **Step 4: Commit.** `git add crates/engine/src/{skills.rs,staging.rs,selection.rs} crates/engine/src/{lib.rs,engine.rs} crates/engine/Cargo.toml crates/engine/tests/skills.rs apps/desktop/src-tauri/src/{commands.rs,lib.rs}`; `git commit -m "feat: add skill roots, trust pins and staged imports"`.

## Task 5: Memory service, review, budgets and deletion

**Files:** Create `crates/engine/src/memory.rs`; modify engine/lib and Tauri commands; tests `crates/engine/tests/agent_data.rs`.

**Interfaces:** `MemoryService` profile/list/search/create/update/pinned/delete/proposals/review/clear/sweep/overview; Engine wrappers derive current project and block destructive calls during active turns. `MemoryInput`/`MemoryPatch`/`MemoryReviewDecision`/`MemoryClear`; `memory_overview` returns global+current counts/pending only. User search is display-redacted/bounded; **manager/UI search and browsing do not update last-used**; separate agent search and turn-injection paths update it for returned/injected ids. All create/edit/approval/import scans use `engine-secrets` before storage (no store-anyway). Transactional caps: profile/pinned 4,000/4,000/3,000 scalars; archives 2,000/8 MiB global, 1,000/4 MiB project, 10,000/40 MiB app; pending 50; tags 20×40. Clear scope removes pending proposals and affected import items/batches; entry delete removes targeting proposals; profile clear drops prior-profile batch copies. Sweeper covers proposals/batches/staging; no active expiry. Agents cannot pin/update another project by id; cross-project write tests.


- [ ] **Step 1: Write failing tests** for direct user save vs proposal, approve/reject/edit/stale base, budgets/caps at scalar boundaries incl. astral, FTS query escaping/no proposals, profile clear/batch copies, delete/clear FTS+proposal+batch effects, source-session unavailable, manager vs agent last-used, memory-overview global+current-only counts, cross-project update/remove denial, scanner failure and no-value retention. Run `cargo test -p engine --test agent_data memory` — FAIL.

- [ ] **Step 2: Implement service/Store helpers/commands** with transactional caps/scans, no-active-turn enforcement and scoped overview.

- [ ] **Step 3: Add canaries/active-turn tests** for global/current only at service/FTS/clear, active-turn blocks, source labels, and ensure manager search/browse leaves last-used unchanged. Run `cargo test -p engine --test agent_data memory` — PASS.

- [ ] **Step 4: Commit.** `git add crates/engine/src/{memory.rs,lib.rs,engine.rs} crates/engine/tests/agent_data.rs apps/desktop/src-tauri/src/{commands.rs,lib.rs}`; `git commit -m "feat: add profile and memory review services"`.

## Task 6: Memory import/export and undo batches

**Files:** Create `crates/engine/src/memory_import.rs`; modify memory service/Store helpers/Tauri; tests `crates/engine/tests/agent_data.rs`.

**Interfaces:** Versioned `elucid.agent-memory` v1 export (global/current only; no sessions/proposals/history/secrets/credentials; project label; pins/profile). Before writing, serialize the complete payload and **rescan with the current detector; refuse on any finding or scanner failure** (plaintext warning; no secret-free forensic claim). Import file ≤4 MiB/≤1,000 entries, staged, source digest/token-bound; unknown/malformed refuse; project entries map only to current project or global (current-project option refused without a project); duplicates skipped in target; profile replacement opt-in with diff; pin preservation opt-in with budget precheck; batch apply/profile replacement one transaction. Batch cap: sweep expired first, **refuse a 101st live batch** with counts/no eviction; 90-day expiry. Undo removes only unchanged entries/pin state, restores profile only on post-import hash, reports conflicts, drops snapshot on restore/conflict, removes undone items and deletes empty batches. Hermes is never read. Tauri commands use picker tokens.


- [ ] **Step 1: Write failing tests** for full JSON shape, digest/token/purpose/expiry, malformed/unknown version, duplicate skip, project mapping/no-project refusal, profile-only leave, replacement diff/undo, pin budget refusal, atomic rollback, limit/cap, 101st refusal, undo after edits/deletes/pin/profile changes, and memory-export refusal after a simulated retained/rule-changed secret. Run `cargo test -p engine --test agent_data memory_import` — FAIL.

- [ ] **Step 2: Implement export/staging/import/undo** with explicit redacted transaction ordering and no overwrite.

- [ ] **Step 3: Add lifecycle tests** for atomic failure, expiry/sweep, profile copy, and report exact removal/restoration/skip. Run `cargo test -p engine --test agent_data memory_import` — PASS.

- [ ] **Step 4: Commit.** `git add crates/engine/src/memory_import.rs crates/engine/src/memory.rs crates/store/src/agent_memory.rs crates/engine/tests/agent_data.rs apps/desktop/src-tauri/src/{commands.rs,lib.rs}`; `git commit -m "feat: add previewable memory import and undo"`.

## Task 7: Session recall, History data and admin wipes

**Files:** Create `crates/engine/src/recall.rs`, `crates/store/src/session_search.rs`; modify services/commands/tests.

**Interfaces:** `RecallService` agent/history search/read; user History always searches retained sessions, agent cross-project requires setting+explicit `all_projects`. Query ≤512 chars/top 20; FTS escaped; only user/assistant rows; full message redacted with `engine-secrets` before snippets; failure blocks; labels project/session/date, redaction count; tool payloads not returned. `memory_settings` cross-project default false. **P3-17 approved 2026-12-23 (full breadth)** `delete_all_agent_memory` (all profile/entries/proposals/batches/memory FTS) and `delete_all_agent_data`: the latter explicitly deletes all retained evidence (Actions, Steps, payloads, run sessions, AI answers), agent sessions/messages/file changes/indexes, all memory/profile/proposals/import batches/indexes, all skill preference/pin rows, and all staged previews/tokens; it does **not** call/reuse `delete_evidence(true)` as an unnamed alias, never deletes skill files/roots, optional-root records, app settings or exports/backups or provider/web copies. It remains its own separately confirmed command with enumerated counts. No agent tool; counts only; no active turn. Existing delete-evidence remains separate.


- [ ] **Step 1: Write failing recall tests** for backfill/role exclusion, current vs all, default-off agent refusal, setting/explicit all, History all-project, redaction of pasted secrets, scanner failure, session prune/source unavailable, filters and bounded reads. Run `cargo test -p engine --test agent_data recall` — FAIL.

- [ ] **Step 2: Implement Store query/redaction and `RecallService`/settings.**

- [ ] **Step 3: Write failing admin tests** for counts-only, no active turn, every P3-17 category (including Actions/Steps/payloads/run sessions/AI answers), prefs/pins/staging, preservation of skill files/roots, optional-root records and settings, and separate memory vs evidence behavior. Run `cargo test -p engine --test agent_data admin` — FAIL.

- [ ] **Step 4: Implement the enumerated wipes and run tests.** `cargo test -p engine --test agent_data recall && cargo test -p engine --test agent_data admin` — PASS.

- [ ] **Step 5: Commit.** `git add crates/engine/src/{recall.rs,memory.rs,skills.rs} crates/store/src/session_search.rs crates/engine/tests/agent_data.rs apps/desktop/src-tauri/src/{commands.rs,lib.rs}`; `git commit -m "feat: add redacted session recall and admin wipes"`.

## Task 8: Agent context/trimming, context seam, skill tool and memory/session tools

**Files:** Create `crates/engine/src/{agent_context.rs,agent_skills.rs,agent_memory.rs}`; modify `agent.rs/lib.rs/engine.rs`, Store helpers, Tauri wire; tests `crates/engine/tests/agent.rs`.

**Interfaces:** `AgentSendRequest.skill_activations: Vec<String>` and `context_items: Vec<AgentContextItem>` as frozen in the API section; existing `session_id`/`prompt`/`profile_id`/`consent_remote` are unchanged and no `provider_id` field is added; `AgentContextItem` uses `provider_text`/`retained_text`/digests/truncated/omitted; `Engine::agent_preview_context`; `AgentTurnContext` holds immutable system/memory/skill catalog/current-turn snapshot. Implement provider grouping/trimming and evidence exactly as in the context section: unit/tool-group atomicity, mandatory set, prior-skill-first/ordinary-next, no orphan, no prompt fallback, 32-scalar message overhead, failure before provider on mandatory overflow, metadata/drop transaction, dedupe/presence and current-turn activation rules. Add only the 5 new tools; preserve 12 existing tools, modes and handler-owned/conditional approvals. Replace `mutating` with `build_only`; add classification-only `writes_or_executes` and no approval-required flag. `write_memory` is Build-only/proposed/no per-call approval; `skill` is read-only and absent without catalog; memory/session tool scoping and redaction as defined. `run_command` approval details show resolved program path and skill-root flag. Phase 3 retains raw history/tool-arg exceptions; phase 5's P5-8 new mutating/execution redaction uses `engine-secrets` and the shared classification, not a phase-3 approval model.


- [ ] **Step 1: Write failing scripted-provider tests** for: system/memory placement and roles; assistant tool-call+result pairing with atomic drop; current prompt/current-turn tool groups/current skill activations retained; prior skill blocks protected and dropped oldest-first with metadata; ordinary history/attachment units drop oldest-first and no orphan/missing group; mandatory overflow fails with no provider call; no duplicate prompt; catalog 64/65 and 12,000/12,001 with omitted evidence/stable sort; no skill → no catalog/tool; disabled/untrusted/changed/removed exclusion; exact body/pages/base; stale/id/path cases; allowed-tools inert; user-selection/stale/dedupe; memory current-project and write-isolation canaries; proposal-only write/no approval; recall default-off/redaction; run_command root flag; raw never in new tool metadata; no-script marker; full 17-tool visibility/approval matrix (including 2B conditional tools). Run `cargo test -p engine --test agent` — FAIL.

- [ ] **Step 2: Implement context assembly/trimming/evidence, tool handlers, `build_only`/classification and preview.** Run the lazy sweep before snapshot. No generic truncation for skill outcomes; exact envelopes. Keep one tool call per reply, modes, approvals, path guards. Per-turn proposal cap 5/app queue cap 50. Phase-5 context items are accepted/validated/scanned/budgeted/persisted as defined, including omitted status; no Phase 5 code is required for phase 3.

- [ ] **Step 3: Add boundary/mid-turn tests** for file change/disable mid-turn, 20,000-char envelope, 12k body/page, long base, current-turn tool invalidity, 8/64 KiB context limits, digest mismatch, omitted/resolver-failure reporting, findings/scanner failure, non-mutating/no-write preview, mandatory profile/pinned overflow, and context-row/provider-reuse absence. Run `cargo test -p engine --test agent && cargo test -p engine --lib` — PASS.

- [ ] **Step 4: Commit.** `git add crates/engine/src/{agent_context.rs,agent_skills.rs,agent_memory.rs,agent.rs,lib.rs} crates/engine/tests/agent.rs crates/store/src/agent_memory.rs`; `git commit -m "feat: expose skills and memory and the agent context seam"`.

## Task 9: UI API client and Skills manager

**Files:** Create `ui/src/components/{SkillsMemoryDialog.tsx,SkillsManager.tsx}` and tests; modify `ui/src/{api.ts,types.ts,styles.css}`.

**Interfaces:** wrappers/DTOs for Task 4 (including master switch, root additions with project binding, picker tokens, import/export preflight/ack, bulk trust, operation log); SkillsMemoryDialog accessible tablist/focus/lazy states with `onDirtyChange(dirty)`; manager shows every candidate/status/key/digest/base/licence/risk/resource tree, scoped roots, hard-failure/secret candidates read-only, preview→enable separation, create/edit raw SKILL.md, delete user-only with transcript/export warning, P3-20 import flow with **no batch-undo control** and explicit delete-path explanation, one shared context row (Task 11), export warnings/acknowledgement, project-binding/read-barrier/egress warnings, no HTML. Master switch hides catalog/tool/picker cross-surface. UI sends picker tokens only; no digest/trust recomputation. Forms report dirty; discard/close guard is wired in Task 11.


- [ ] **Step 1: Write failing tests** for all state/command rendering, hard-failed not enableable/selectable, preview digest enable, import-disabled→enable, occupied destination, no P3-20 undo control/delete-path copy, invalid save preservation, root removal/readd, suggestions add read-only records with skills still disabled, bulk trust mismatch, scope labels, master switch, export findings/binary acknowledgement, license/risk/labels, read-barrier, `<script>` text, dirty callback, astral counts. Run `npm --prefix ui test -- --run src/components/SkillsMemoryDialog.test.tsx` — FAIL.

- [ ] **Step 2: Implement dialogs/manager** with native Rust picker commands, no client-side trust/manifest decisions, no HTML.

- [ ] **Step 3: Add keyboard/a11y tests** for tabs/focus/trap/return, explicit actions, error summaries, polite announcements, reduced motion, master-switch/picker keyboard path, lazy lists and dark/light/high-contrast axe. Run `npm --prefix ui test -- --run src/components/SkillsMemoryDialog.a11y.test.tsx` — PASS.

- [ ] **Step 4: Commit.** `git add ui/src/{api.ts,types.ts,styles.css} ui/src/components/{SkillsMemoryDialog.tsx,SkillsManager.tsx,SkillsMemoryDialog.test.tsx,SkillsMemoryDialog.a11y.test.tsx}`; `git commit -m "feat: add the Skills manager dialog"`.

## Task 10: Memory manager, import undo and History tabs

**Files:** Create `ui/src/components/{MemoryManager.tsx,SessionHistory.tsx}` and tests; modify `SkillsMemoryDialog.tsx`/styles/API types.

**Interfaces:** MemoryManager profile/entries/pending/filters/search/add/edit/pin/unpin/delete/clear, scalar character counts, budgets, exact review actions, import preview/options/profile diff/pin effects/target mapping, batch list/undo/conflict reports, overview badge count from `memory_overview`, memory-export scan refusal, source links/unavailable, project-binding/rename and egress warnings, dirty state. It shows only global/current data; P3-17 admin wipe lives in Data & diagnostics. SessionHistory redacted snippets/labels/project filter/open, project-unavailable disabled reason, off-by-default agent-recall setting with egress warning, History not gated; no HTML. Tauri pickers only. Destructive active-turn errors are surfaced. `onOpenSession` wiring follows Task 11.


- [ ] **Step 1: Write failing Memory tests** for scalar counts (astral), scope filtering/two-project canary, pin/budget, review edit/stale/reject, capped create, manager search no last-used, import options/cap/undo/conflicts, memory-export refusal, clear warnings, source unavailable, settings default-off, provider/web warning, script-tag text, dirty state. Run `npm --prefix ui test -- --run src/components/MemoryManager.test.tsx` — FAIL.

- [ ] **Step 2: Implement manager/API wiring** with Rust pickers and token handling.

- [ ] **Step 3: Write failing History tests** for all-project search, filter, redaction, labels, unavailable project, open callback, keyboard/axe. Run `npm --prefix ui test -- --run src/components/SessionHistory.test.tsx` — FAIL.

- [ ] **Step 4: Implement History and run focused tests.** `npm --prefix ui test -- --run src/components/MemoryManager.test.tsx src/components/SessionHistory.test.tsx src/components/SkillsMemoryDialog.a11y.test.tsx` — PASS.

- [ ] **Step 5: Commit.** `git add ui/src/components/{MemoryManager.tsx,SessionHistory.tsx,MemoryManager.test.tsx,SessionHistory.test.tsx,SkillsMemoryDialog.tsx,SkillsMemoryDialog.a11y.test.tsx} ui/src/{api.ts,types.ts}`; `git commit -m "feat: add memory management and session history views"`.

## Task 11: Agent picker/cards, turn evidence, composer host, admin UI and App wiring

**Files:** Create `ui/src/agent/contextExtensions.ts`, `ui/src/components/{SkillPicker.tsx,AgentTurnEvidence.tsx}` and tests; modify `AgentPanel.tsx`, `DataDialog.tsx`, `WebAccessDialog.tsx`, `App.tsx`, types/api/App a11y tests.

**Interfaces:** App owns dialog open/dirty/close and pending open-session target; a shared guard covers unsaved manager forms and `onOpenChange(false)`, project switch, History navigation and command palette; cancel keeps focus/text, confirm discards; destructive Engine errors still surface. It renders the Skills & memory dialog and passes current project/open-session. The composer host registers skill chips plus phase-5 extension sources from `ui/src/agent/contextExtensions/*` using the contract in the context section; there is one keyboard/focus row, one budget display, one send payload (`skillActivations`, `contextItems`); no second picker/store. Picker is from effective user choices, not model catalog; stale selection errors; labelled user/model cards and evidence show actor/digest/base/resources/present/dropped, and skill cards label metadata “Informational — not permissions”. `write_memory` results link to Memory. Data dialog shows counts and enumerates the P3-17 full wipe categories/confirmation (approved full breadth), keeps delete-evidence separate, and shows no other-project content. WebAccess/SkillsMemory carry egress warnings. Approval renderer shows resolved run_command program path and skill-root flag, preserving 2B test-tool/approval renderers. No 2B sidebar view; no phase-5 attachment UI yet (phase-5 extension only).


- [ ] **Step 1: Write failing integration tests** for picker/payload/stale errors, pending badge scoped counts, one row with a synthetic extension, context/evidence cards/labels, no fake prompt, final-answer/approval cards, script-root detail, Data wipe categories/counts, Web egress, command palette, App open-session and guard behavior, unsaved profile/memory/SKILL.md close/switch/History confirm/cancel, master switch hiding all surfaces, no new 2B view, HTML escaping. Run `npm --prefix ui test -- --run src/components/AgentPanel.test.tsx` — FAIL.

- [ ] **Step 2: Implement components/helpers and App wiring**, using only existing UI dependencies and the phase-3-owned host; preserve focus and disabled/error states.

- [ ] **Step 3: Add keyboard/a11y/regression tests**, including 2B approval renderers, reduced motion, announcements and dark/light/high-contrast axe. Run `npm --prefix ui test -- --run src/components/AgentPanel.test.tsx src/components/DataDialog.test.tsx src/components/WebAccessDialog.test.tsx src/App.a11y.test.tsx` — PASS.

- [ ] **Step 4: Commit.** `git add ui/src/agent/contextExtensions.ts ui/src/components/{SkillPicker.tsx,AgentTurnEvidence.tsx,AgentPanel.tsx,DataDialog.tsx,WebAccessDialog.tsx} ui/src/App.tsx ui/src/{api.ts,types.ts} ui/src/App.a11y.test.tsx ui/src/components/{AgentPanel.test.tsx,DataDialog.test.tsx,WebAccessDialog.test.tsx}`; `git commit -m "feat: integrate skills, memory and the context host into the agent UI"`.

## Task 12: P3-4 bundled-content gate — no bundled skill

**Files:** Add/modify focused tests under `crates/engine/tests/skills.rs` and the package/desktop tests. Do **not** create `apps/desktop/src-tauri/skills/`, do not modify the `tauri.conf.json` resource map, and add no licence/notices/SBOM entry.

**Interfaces:** P3-4 is decided: no bundled skill content or licence is approved, so this task ships none. The bundled root remains `resource_dir()/skills/`, read-only/package-trusted, and is absent; Task 4 tests the empty/root seam with a synthetic fixture. Assert that the package/root contains no bundled skill and record the gate. No content, resource map, notices/SBOM entry or remote install is added. If exact content/licence is later proposed, that needs an explicit new user approval and plan change; it must not be slipped into this task or the security review.

- [ ] **Step 1: Confirm the recorded P3-4 decision still reads "no bundled skill".** If content/licence is proposed without explicit user approval, stop and record a blocker; do not touch the tree.
- [ ] **Step 2: Add/verify the empty bundled-root and package-absence assertion**, and document the gate. Run `cargo test -p engine --test skills` plus the focused desktop/package tests. Do not create a skills directory or resource mapping.
- [ ] **Step 3: Commit** the empty-case assertion and gate note: `git add crates/engine/tests/skills.rs` (plus focused test files touched); `git commit -m "test: assert no bundled skill content"`.

## Task 13: Hardening, security review, live checks and evidence

**Files:** Add/modify tests under `crates/*/tests`, `ui/src/**/*.test.tsx`; fix only findings; add `docs/research/2026-12-22-phase3-skills-memory-live-check.md`; screenshots/logs stay outside repo.


- [ ] **Step 1: Run full gates and dependency checks** (`cargo deny check`; verify no third-party lock additions). Record exact results; no skipped/gated test is a pass.

- [ ] **Step 2: Re-run all boundary/security cases**, including paired tool-call/result trimming, mandatory overflow, no orphan/no duplicate prompt, current-turn skill/tool protection, phase-5 context acceptance/drop/redaction, P3-17 enumerated wipe, root denial/no-clients writes, no-script marker, export preflight/refusal, master switch, catalog caps, cross-project write canaries, unsaved guard, 2B conditional approvals and phase 2A/2B regressions. Run the relevant focused tests plus the 2B agent tests at the closure commit.

- [ ] **Step 3: Run real-window live checks** with a fresh data dir and disposable projects: nested import→preview digest→disabled→enable→complete body/base/paged resource; source/staged tamper refusal; disable/root removal exclusion while project `read_file` still reads; manager create/edit; two-project memory isolation/global follow/cross-project recall off/on/redaction/History navigation; import/profile replacement/undo/caps; clear/delete/full wipe with DB counts; rename/copy limitation; phase 2B Tests view and phase 2A terminal regression. Use a local provider; never live user data.

- [ ] **Step 4: Independent whole-branch security/privacy review**, with finding dispositions; every fix gets a failing test first. Stop packaging on unresolved Critical/Important findings or P3 deviations.

- [ ] **Step 5: Re-run gates/live checks after fixes**, then commit: `git add crates ui docs/research/2026-12-22-phase3-skills-memory-live-check.md`; `git commit -m "fix: close phase 3 skills and memory verification findings"`.

## Task 14: Docs, notices/SBOM and package evidence

**Files:** Modify `README.md`, program design/research status, `docs/release/third-party-notices.md`, `docs/release/sbom/README.md` and SBOMs, add `docs/release/2026-12-22-phase3-skills-memory.md`; no new runtime behavior.


- [ ] **Step 1: Refresh dependency/licence evidence.** Confirm no new third-party versions/npm packages; run `cargo deny check`. Regenerate with the established commands: `SOURCE_DATE_EPOCH=$(git show -s --format=%ct HEAD) cargo cyclonedx --manifest-path apps/desktop/src-tauri/Cargo.toml --format json --spec-version 1.6 --target all --no-build-deps --override-filename engine-0.1-rust`; `python3 scripts/normalize-rust-sbom.py --input apps/desktop/src-tauri/engine-0.1-rust.json --output docs/release/sbom/engine-0.1-rust.cdx.json`; `(cd ui && npm sbom --package-lock-only --omit=dev --sbom-format cyclonedx --sbom-type application > ../docs/release/sbom/engine-0.1-ui.cdx.json)`; merge the four BOMs with `cyclonedx-linux-x64 merge --input-files docs/release/sbom/engine-0.1-{rust,ui,jvm-extension,otel-javaagent}.cdx.json --hierarchical --name Engine --version 0.1.0 --output-version v1_6 --output-file docs/release/sbom/engine-0.1.cdx.json`. Update notices/counts for new workspace crates; Task 12 adds no bundled content and therefore no content licence/notices/SBOM entry. Do not weaken the allowlist.

- [ ] **Step 2: Package and inspect** with the established path (`SOURCE_DATE_EPOCH=$(git show -s --format=%ct HEAD)`; from `apps/desktop`, `../../ui/node_modules/.bin/tauri build --ci --bundles deb,rpm,appimage,pacman`). Verify resource/notices/SBOM placements, no staging/fixtures/secrets, installed-package launch and phase 3 live check; record hashes, unsigned/not-published status, version `0.1.0` and clean-install limits.

- [ ] **Step 3: Write the release record and program reconciliation.** Document skills scopes/trust/import/export, script/base and read-barrier residuals, group/tool/truncation/context behavior, phase-5 seam/ownership, memory/profile/caps/review/import/undo, recall default-off, the exact P3-17 wipe matrix and residual SQLite/WAL/backups/provider copies. Amend the program design's “any import is reversible” wording for P3-20's skill-import exception. Note that phase-5 P5-8 supersedes the phase-3 raw tool-call argument exception for new mutating/execution calls when delivered, while ordinary prose/legacy data remain raw. Update phase status/research pointers and the spec snapshot commit/digest; do not claim phases 4+ or the whole program.

- [ ] **Step 4: Commit** the docs/notices/SBOM/release files with the exact package evidence.
  ```bash
  git add README.md docs/superpowers/specs/2026-12-21-elucid-workspace-program-design.md docs/research/2026-12-21-elucid-workspace-program-research.md docs/research/2026-12-22-phase3-skills-memory-live-check.md docs/release/third-party-notices.md docs/release/sbom docs/release/2026-12-22-phase3-skills-memory.md
  git commit -m "docs: record phase 3 verification and package"
  ```

## Risks and open questions

- **P3-4 (decided):** no bundled skill content/licence is approved; Task 12 ships none and asserts/documents the empty root. Exact content would require a new explicit user approval and plan change. No post-security-review addition.
- **P3-17 (approved full breadth):** the all-evidence/all-memory/all-session wipe is a separate, enumerated, confirmed command and must not reuse the existing whole-evidence delete as an alias. A narrower wipe would require a separate decision/command; this plan does not silently reinterpret it.
- **Plan-level assumptions:** manager edits raw `SKILL.md` only (resources via import or revealed-folder edit + reload/review); one memory-import target (current project or global) applies to all project entries; 15-minute picker/review tokens; one live provider budget/trim policy for model and user. Confirm at approval.
- **Phase-5 alignment:** the phase-5 plan now requests this seam and already uses `engine-secrets`. It still says phase 3 "splits build-only/approval capabilities"; that must read `build_only` mode visibility plus classification-only `writes_or_executes`, with approvals handler-owned and conditional. It must consume `AgentContextItem`/`contextItems`, `AgentContextPreview` and the extension registry, and must not add an `attachments` request field, a second context store, a parallel approval model or `engine-evidence` persistence.
- **Performance/security risks:** rehashing large skill trees before each turn; secret-heuristic false positives/negatives; raw session FTS and raw history residual; migration/backfill startup time; full skill-tree/JSON export scans; App/session remount/dirty-guard complexity; a changed 2B close commit changing tool count/migration number; package/SBOM drift; no at-rest encryption/OS sandbox/forensic wipe/provider-copy deletion claim.
