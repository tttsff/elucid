# engine-languages

Bundled, read-only language providers for Engine's Universal Code Model (UCM). The crate contains the provider contract, the provider registry, the text provider, language detection, and the tree-sitter grammar pack. No project-provided grammar, network fetch, runtime adapter, or framework is used here.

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

All grammar facts are syntactic (`origin: grammar`, `confidence: syntactic`). The pack currently lowers through one shared AST traversal with per-language node rules. A recovered tree with syntax errors is reported as `ParseFailed`; the scanner then records an error state and keeps the text file fact instead of presenting recovered names/ranges as a successful parse. General references cover non-declaration identifiers including JSX component names, Java annotations, parameter types, generic bounds/defaults and operand positions; binding names, member/property names, imports and call targets are excluded. Tree-sitter S-expression query assets, additional languages, LSP enrichment, and richer Rust/Go containment links are follow-up provider work. `ProviderInfo` capabilities and version are pack-level; per-language capability detail and grammar-crate provenance remain follow-up work. The text provider always supplies the file fact for decodable files, while optional LSP providers will live outside this bundled grammar pack.
