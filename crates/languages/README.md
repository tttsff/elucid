# engine-languages

Read-only language providers for Engine's Universal Code Model (UCM). The crate contains the provider contract, the provider registry, the text provider, language detection, the tree-sitter grammar pack and the optional LSP module. No project-provided grammar, network fetch, runtime adapter or framework is used here. LSP servers are user-installed external tools, started only when the user explicitly enables them.

## Packaged languages

`ProviderInfo.languages` and the packed language IDs exposed by the registry are:

| Language ID | Grammar crate | Lowered facts |
|---|---|---|
| `typescript`, `tsx` | `tree-sitter-typescript` 0.23 | functions, types, methods, imports, calls, references, signatures, docs |
| `javascript` | `tree-sitter-javascript` 0.25 | functions, types, methods, imports, calls, references, signatures, docs |
| `python` | `tree-sitter-python` 0.25 | functions, types, methods, imports, calls, references, signatures, docs |
| `java` | `tree-sitter-java` 0.23 | classes/interfaces/enums/records, methods/constructors, imports, calls, references, signatures, docs |
| `yaml` | `tree-sitter-yaml` 0.7 | nested mapping keys with sequence indexes |
| `hcl` | `tree-sitter-hcl` 1.1 | blocks/labels, nested blocks, literal module sources, `var.*`/`module.*` references |
| `json` | `tree-sitter-json` 0.24 | nested object keys with array indexes |
| `toml` | `tree-sitter-toml-ng` 0.7 | tables, table arrays, dotted keys, inline tables |
| `markdown` | `tree-sitter-md` 0.5 | heading hierarchy as document sections |
| `bash` | `tree-sitter-bash` 0.25 | function definitions |
| `rust` | `tree-sitter-rust` 0.24 | functions, types, methods qualified by impl type, `use` imports, calls, references |
| `go` | `tree-sitter-go` 0.25 | functions, types, methods qualified by receiver type, imports, calls, references |
| `sql` | `tree-sitter-sequel` 0.3 | `CREATE TABLE` / `CREATE VIEW` names as config entities |
| `html` | `tree-sitter-html` 0.23 | element `id` attributes as config entities |
| `css` | `tree-sitter-css` 0.25 | rule-set selector lists as config entities |

`tree-sitter-md` is used instead of `tree-sitter-markdown` because the latter pins the tree-sitter 0.19 API and would introduce an incompatible second parser runtime.

## Current lowering scope

All grammar facts are syntactic (`origin: grammar`, `confidence: syntactic`). The pack currently lowers through one shared AST traversal with per-language node rules. A tree with syntax errors retains the facts recovered from its valid subtrees and sets `ProviderOutput.partial_parse`; the scanner marks the file as an error while keeping those recovered facts. A tree with no recovered nodes or edges is reported as `ParseFailed`, and the scanner then keeps the text file fact. General references cover non-declaration identifiers including JSX component names, Java annotations, parameter types, generic bounds/defaults and operand positions; binding names, member/property names, imports and call targets are excluded. Tree-sitter S-expression query assets, additional languages and richer Rust/Go containment links are follow-up provider work. `ProviderInfo` capabilities and version are pack-level; per-language capability detail and grammar-crate provenance remain follow-up work. The text provider always supplies the file fact for decodable files. The optional LSP module lives in `src/lsp`; it never changes this bundled baseline and does not run for disabled servers.

## Optional LSP provider

`src/lsp` is a read-only, user-enabled semantic provider. It starts locally installed standard language servers as child processes, asks only for navigation/language facts and merges those facts into the UCM as `origin: lsp`, `confidence: resolved` with provider id/version and file hash. It is disabled by default; the engine never downloads, installs, bundles or auto-starts a server, and never runs a command supplied by the repository.

### Catalog

| Server id | Languages | Default command |
|---|---|---|
| `typescript` | `typescript`, `tsx`, `javascript` | `typescript-language-server --stdio` |
| `python` | `python` | `pyright-langserver --stdio` |
| `java` | `java` | `jdtls` |
| `rust` | `rust` | `rust-analyzer` |
| `go` | `go` | `gopls` |

The catalog is plain data in `src/lsp/catalog.rs`; there is no general server registry, download flow or automatic installation in 0.1. The Engine stores global settings (enabled flag and optional command override) in SQLite migration 0004 and exposes them through `LspServerSetting`.

### Command and scope policy

Commands are parsed into argv without a shell. The program is resolved from an absolute path or the user's `PATH`, and a candidate whose lexical path or resolved target lies inside the project root is rejected. The child environment also drops empty, relative and project-local `PATH` entries, so an `/usr/bin/env`-style launcher shebang cannot resolve a project-supplied interpreter. A command supplied by the project is never started. The manager starts a server only when it is enabled and an eligible content file needs it, scopes the process to the canonical project root/cwd and checks the canonical root on every result. A missing command is reported as `missing`; an unknown server id or malformed command is rejected or reported as unavailable. There are no downloads, no server bundling and no repository-provided server binaries. Each session runs in its own process group; shutdown, timeout and drop paths kill the group and wait on their readers and writer only for a bounded grace period, then detach any remaining reader that is still blocked on a detached descendant.

### Requests, positions and limits

The client allowlist is `initialize`, `shutdown`, `textDocument/documentSymbol`, `workspace/symbol`, `textDocument/definition`, `textDocument/references`, `textDocument/typeDefinition`, `textDocument/hover`, `textDocument/prepareCallHierarchy`, `callHierarchy/incomingCalls` and `callHierarchy/outgoingCalls`. It sends `initialized`, `exit`, `textDocument/didOpen`, `textDocument/didChange` and `textDocument/didClose`. It sends no rename, edit, formatting, code-action, workspace-command or server-install request. Server-to-client progress/capability registration is acknowledged, `workspace/workspaceFolders` is answered, and every other server request (including `workspace/applyEdit`) is refused.

Positions use the LSP UTF-16 protocol representation and are converted to and from the UCM byte positions. The default bounds are 10 s initialize, 5 s per request, 2 s shutdown, 16 MiB per JSON-RPC message, 8 KiB per header line, 16 KiB of captured stderr, 2,000 symbols and 2,000 data queries per session collection; lifecycle messages do not consume the query budget. Writes, including document-sync notifications, have deadlines and a bounded outgoing queue; the incoming response queue is bounded, unsolicited responses are dropped while idle, and request waits recheck the deadline after every queued event. The client parses Content-Length framing and fails a session on protocol errors or truncation rather than publishing partial resolved facts.

### Facts, merge and fallback

- Definitions resolve grammar reference sites (calls, references, configuration references); references and call-hierarchy results become resolved edges; type-definition results are used only where no resolved reference edge exists; hover documentation attaches to the symbol fact.
- A matched grammar node keeps its ID and non-provenance attributes while its origin/confidence becomes LSP/resolved; unmatched LSP nodes use stable server-qualified IDs. Grammar facts remain in `ucm.conflicts`. Only files in the active inventory and under the canonical project root can contribute.
- Missing, crashing, timed-out, protocol-failing, disabled or capability-lacking servers publish no resolved facts. Grammar/text facts, file accounting, indexing and navigation remain available and the provider status carries a reason. Hard start, crash and protocol failures are sticky until an explicit rebuild or settings change creates a fresh manager; a request timeout is retried on the next collection, and a missing command is rechecked.
- Sessions are per active project and lazily started. Opening, rebuilding, include-excluded or changing settings replaces the manager; switching projects, deleting the index or closing the engine stops sessions. Per-session document state is synchronized for eligible sources read through the secured file path.

### Engine and UI integration

The Engine owns `LspManager` lifecycle and validates settings changes under its commit lock. `Engine::language_servers` returns the catalog statuses and `Engine::set_language_server` persists, replaces the manager, restarts indexing and returns the new statuses. Tauri exposes `language_servers` and `set_language_server`. The Index dialog's Language servers section displays status/reason/executable/effective command and applies the enabled flag and optional command override. This is the complete M1C surface; a full settings sheet, additional server registry and diagnostic/semantic-token surfaces are later work.

### Tests and test peer

`crates/lsp-test-server` is a publish-false, test-only peer speaking Content-Length JSON-RPC over stdio. It logs received methods and has `full`, `crash`, `hang`, `no-references`, `outside-definition`, `definitions-only`, `type-definitions-only` and `request-edit` modes. It is not shipped with the app.

From the repository root:

```sh
cargo build -p engine-lsp-test-server
cargo test -p engine-languages
cargo test -p engine-code
cargo test -p engine
npm --prefix ui test -- --run
```

`crates/languages/tests/lsp_manager.rs` covers lifecycle, request/capability isolation, position conversion, symbol/query limits and relationships. `crates/languages/tests/provider_contract.rs` checks grammar/text/LSP provenance, merge conflicts and missing-server fallback. `crates/engine/tests/lsp_lifecycle.rs` checks resolved facts, conflict retention, read-only method logs, setting persistence, project switches, delete/rebuild and grammar/text fallback. `crates/code/tests/lsp_enrichment.rs` checks source revalidation and crash fallback.
