# Elucid 0.1 CycloneDX SBOMs

Source-level release SBOMs for Elucid 0.1. The aggregate file is the one shipped in
release packages under `notices/engine-0.1.cdx.json`.

| File | Scope | Generator |
| --- | --- | --- |
| `engine-0.1.cdx.json` | Aggregate Elucid 0.1.0 with four nested BOMs | CycloneDX CLI 0.33.1 hierarchical merge |
| `engine-0.1-rust.cdx.json` | Rust workspace and desktop dependency graph | cargo-cyclonedx 0.5.10 + `scripts/normalize-rust-sbom.py` |
| `engine-0.1-ui.cdx.json` | Production npm dependencies of `ui` | `npm sbom` |
| `engine-0.1-jvm-extension.cdx.json` | `engine-jvm-agent` with provided compile dependencies | cyclonedx-maven-plugin 2.9.3 |
| `engine-0.1-otel-javaagent.cdx.json` | Bundled OpenTelemetry Java agent 2.34.0 and its shaded dependencies | `scripts/generate-otel-agent-sbom.py` |

## Scope notes

- The Rust BOM comes from the resolved workspace graph for all targets and includes
  build/test-only and non-host-target dependencies. It is a conservative inventory, not a
  per-binary runtime link map.
- The UI BOM contains production dependencies only; Vitest, Vite and TypeScript are
  development dependencies and are not included.
- The JVM extension BOM includes provided OpenTelemetry extension API dependencies; the
  agent supplies them at runtime.
- The OTel agent BOM records only root-to-component dependency edges; component licences
  come from the agent's embedded `META-INF/licenses/licenses.md` report, copied to
  `../licenses/opentelemetry-javaagent-2.34.0-licenses.md`.
- The aggregate BOM and each ecosystem BOM validate with CycloneDX CLI 0.33.1 (the UI BOM
  uses CycloneDX 1.5; the others 1.6). The SBOMs are not signed or attested.
