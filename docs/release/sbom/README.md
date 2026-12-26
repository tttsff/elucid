# Engine 0.1 CycloneDX SBOMs

These are source-level release SBOMs generated for Engine 0.1. The aggregate file is the one shipped in release packages under `notices/engine-0.1.cdx.json`.

| File | Scope | Generator |
| --- | --- | --- |
| `engine-0.1.cdx.json` | Aggregate `Engine` 0.1.0 with four nested BOMs (1,102 components recursively) | CycloneDX CLI 0.33.1 hierarchical merge |
| `engine-0.1-rust.cdx.json` | Rust workspace/desktop dependency graph (703 components, including the first-party `engine-testing`, `engine-secrets` and `engine-skills` crates) | cargo-cyclonedx 0.5.10 + `scripts/normalize-rust-sbom.py` |
| `engine-0.1-ui.cdx.json` | Production npm dependencies of `ui` (312 components, including RapiDoc) | `npm sbom` |
| `engine-0.1-jvm-extension.cdx.json` | `engine-jvm-agent` with provided compile dependencies (19 components) | cyclonedx-maven-plugin 2.9.3 |
| `engine-0.1-otel-javaagent.cdx.json` | Bundled OpenTelemetry Java agent 2.34.0 and 64 shaded dependencies | `scripts/generate-otel-agent-sbom.py` |

## Scope notes

- The Rust BOM comes from the resolved workspace graph for all targets and includes dev/test-only and non-host-target dependencies. It is a conservative inventory, not a per-binary runtime link map.
- The UI BOM contains production dependencies only; Vitest, Vite and TypeScript are development dependencies and are not included.
- The JVM extension BOM includes provided OpenTelemetry extension API dependencies; the agent supplies them at runtime.
- The OTel agent BOM records only root-to-component dependency edges; component licences come from the agent's embedded `META-INF/licenses/licenses.md` report. Its full text is copied to `../licenses/opentelemetry-javaagent-2.34.0-licenses.md`.
- Engine's own workspace components have no licence field because the project owner has not selected Engine's licence. The aggregate root does not assert an Engine licence.
- The aggregate BOM and each ecosystem BOM validate with CycloneDX CLI 0.33.1 (the UI BOM uses CycloneDX 1.5; the others 1.6).
- The SBOMs are not signed or attested.
- **Historical 0.1 branch package.** The package from source commit `3f8407e` and its packaged-copy verification are recorded in the [final branch build notes](../2026-12-20-engine-0.1-final-build.md). That package's embedded aggregate BOM matches this repository file; its embedded notices match the `3f8407e` tree, and the repository notice at that time added a link to that build record with no dependency or licence change. The later [Elucid/Story-source-fallback package](../2026-12-20-elucid-story-fallback-build.md) reuses this aggregate BOM with the same counts and roots; later builds update the notices further. This bullet is historical and is not the final 2B package.

The final phase 2B refresh (Rust 701, aggregate 1,100) and its hashes are
recorded in the [Test Explorer build notes](../2026-12-21-test-explorer.md).

The phase 3 refresh on 2026-12-26 adds the first-party `engine-secrets` and
`engine-skills` workspace crates: Rust 703 and aggregate 1,102 recursively
(703 + 312 + 19 + 64 + 4 nested root components). UI, JVM-extension and OTel
membership is unchanged, and no third-party dependency was added.
Final review D accepted final package `9b67661`/code `4e54f35`; final 2B sign-off
is recorded in that release record, and the package/notices/SBOM bytes are
unchanged.

## Regeneration

The files were generated on 2026-12-20 and refreshed for phase 2B on 2026-12-23 from final code/design `4e54f35` (release tree `9b67661`). At the phase 2B refresh the Rust graph had 701 components; phase 3 adds `engine-secrets` and `engine-skills`, for 703 currently (the 2A graph plus the first-party workspace crates; the `engine` dev-dependency edge only reuses the existing `rusqlite` crate and adds no SBOM package). The production UI graph has 312 components after RapiDoc and the phase 2A `@xterm/addon-search` 0.16.0 and `@xterm/addon-web-links` 0.12.0 additions; it was regenerated on 2026-12-23 and is unchanged in membership. The 2B work adds no third-party Rust or npm dependency. Native PipeWire was removed from the final package, which removed the libspa/bindgen chain. The JVM extension (19) and OTel agent (64) BOMs are unchanged. The current aggregate has 1,102 components recursively (703 + 312 + 19 + 64 + 4 nested root components) and validates with CycloneDX CLI 0.33.1. In outline:

```sh
# Rust (cargo-cyclonedx 0.5.10)
SOURCE_DATE_EPOCH=$(git show -s --format=%ct HEAD) \
  cargo cyclonedx --manifest-path apps/desktop/src-tauri/Cargo.toml \
  --format json --spec-version 1.6 --target all --no-build-deps \
  --override-filename engine-0.1-rust
python3 scripts/normalize-rust-sbom.py \
  --input apps/desktop/src-tauri/engine-0.1-rust.json \
  --output docs/release/sbom/engine-0.1-rust.cdx.json
# cargo-cyclonedx also writes one file per workspace crate; remove those.

# UI (npm)
(cd ui && npm sbom --package-lock-only --omit=dev --sbom-format cyclonedx \
  --sbom-type application > ../docs/release/sbom/engine-0.1-ui.cdx.json)

# JVM extension (Maven + cyclonedx-maven-plugin 2.9.3)
mvn -q -f agents/jvm/pom.xml \
  org.cyclonedx:cyclonedx-maven-plugin:2.9.3:makeAggregateBom \
  -DoutputFormat=json -DoutputName=engine-0.1-jvm-extension \
  -DincludeTestScope=false -DincludeProvidedScope=true

# OpenTelemetry Java agent
python3 scripts/generate-otel-agent-sbom.py \
  --jar agents/jvm/target/otel/opentelemetry-javaagent.jar \
  --output docs/release/sbom/engine-0.1-otel-javaagent.cdx.json

# Aggregate (CycloneDX CLI 0.33.1)
cyclonedx-linux-x64 merge \
  --input-files docs/release/sbom/engine-0.1-rust.cdx.json \
    docs/release/sbom/engine-0.1-ui.cdx.json \
    docs/release/sbom/engine-0.1-jvm-extension.cdx.json \
    docs/release/sbom/engine-0.1-otel-javaagent.cdx.json \
  --hierarchical --name Engine --version 0.1.0 --output-version v1_6 \
  --output-file docs/release/sbom/engine-0.1.cdx.json
```
