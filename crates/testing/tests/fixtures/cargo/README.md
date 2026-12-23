# Cargo provider fixtures

All fixture projects are self-contained (`[workspace]` where needed) and are
excluded from the Elucid workspace. `fake-tokio` is a test-only proc-macro
stub used solely to compile `#[tokio::test] async fn` scanner cases without a
network dependency; it is our own fixture code, not an external crate.

## Fixture projects

- `simple/` — standalone package with scanner cases (inline modules, async
  attribute, ignored test); used for roots/profile tests.
- `workspace/` — root package `engine-root` plus `api` and `cli` members;
  `api` is a workspace member with a path dev-dependency on `fake-tokio`
  outside the workspace directory (not a member).
- `workspace-glob/`, `workspace-exclude/`, `workspace-exclude-literal/`,
  `workspace-glob-deep/` — member glob expansion (`*`, `?`, multi-segment)
  and exclude handling (Cargo excludes glob-expanded members but a literal
  `members` entry still wins over `exclude`).
- `workspace-auto/` — package root with `[workspace]` and no `members` key;
  `included` and `included/nested` are auto-members through path dependencies
  (one inherited via `[workspace.dependencies]`), `excluded` is excluded.
- `targets/` — real lib/bin/integration targets sharing the name `targets`,
  custom `[[bin]]`/`[[test]]` paths, nested integration dir, inline and
  out-of-line modules, `pub(self) mod`, async attribute, doctest, ignored
  test, a macro-generated test with no source location, and an undeterminable
  location for file-scope fallback coverage.
- `failing/` — compiles; two targets both contain a failing test named
  `shared_failure`, and the lib test prints `error:`, `failures:` and a fake
  `test result:` line before panicking.
- `failing-multi-target/` — compiles; lib (5 tests, one failing and one
  ignored), bin (1 passing) and integration (1 passing) targets. The provided
  plan must pass `--no-fail-fast` so all seven tests are reported after the
  lib failure, matching the live `t10-cargo` fixture (7 = 5 passed / 1 failed
  / 1 skipped).
- `empty/` — package with no tests (empty `--list` capture).
- `compile-error/` — intentionally does not compile; used only for the
  captured `--list` failure.
- `nextest-sample/` — source project matching the real nextest 0.9.154
  captures (lib, bin, integration test, example, ignored and failing tests).
- `proc-macro-pkg/` — `[lib] proc-macro = true` package used to prove that
  nextest's `proc-macro` kind and the libtest header path produce the same
  canonical `lib` ids.

## Captured files

Captured with `cargo 1.100.1 (3acc79c0c 2026-11-05)` and `rustc 1.100.1` on
2026-12-22. Paths are sanitized to `/project` and `/rust/lib`. Compile
progress was removed from captures by building the fixture first; the
remaining "Finished" line is real.

- `list-api.{stdout,stderr}`, `list-root.{stdout,stderr}`,
  `list-cli.{stdout,stderr}` — `cargo test --package <pkg> -- --list` for
  workspace members/root. Target headers are on stderr, test sections on
  stdout, including the zero-test doctest section.
- `list-targets.{stdout,stderr}` — the rich `targets/` fixture.
- `list-empty.{stdout,stderr}`, `list-proc-macro.{stdout,stderr}`.
- `list-compile-error.{stdout,stderr}` — real failing `--list`.
- `libtest-pass-combined.txt` — `cargo test --color never --package targets`
  with stdout/stderr combined (passes, ignored test, doctest section).
- `libtest-fail-combined.txt` — `cargo test --color never --package failing
  --no-fail-fast` with stdio combined. `--no-fail-fast` was used only to
  capture both failing targets in one parser sample; the provider does not
  pass that flag.

## Real nextest 0.9.154 captures

Captured with the checksum-verified `cargo-nextest` 0.9.154
(`9849ad241 2026-12-14`) used via a temporary PATH prefix, then sanitized.
The exact commands and raw capture sets are external development evidence,
not part of this repository.

- `list-nextest.json` — capture 11, `cargo nextest list --package
  nextest-sample --all-targets --message-format json` (current schema: no top-
  level `schema-version`, `binary-id` equals the suite key; lib package
  `nextest-sample`, lib binary `nextest_sample`).
- `list-nextest-proc-macro.json` — current `cargo nextest list --package
  proc-macro-pkg --message-format json` with `kind: "proc-macro"`.
- `nextest-plus-pass.json` — capture 14, `--message-format libtest-json-plus`
  with interleaved/repeated suites and started-only ignored tests.
- `nextest-plus-fail.json` — capture 17, failed test with bounded `stdout`.
- `nextest-plus-all-fail.json` — capture 19, includes a real `ignored` event
  (no `message`/`reason`) and interleaved suites.
- `nextest-plus-all-pass.json` — capture 25.
- `nextest-plain-no-metadata.json` — capture 13, plain `libtest-json` (no
  `nextest` suite metadata); used to prove the plus parser fails visibly
  instead of silently dropping results.

## Hand-written (synthetic) parser samples

These are deliberately synthetic and are not 0.9.154 captures:

- `list-nextest-synthetic-bench.json` — adds a bench suite to the real list
  fixture to pin bench skipping.
- `nextest-retry.json` — docs-contract `#2`/`#3` final retry suffixes.
- `nextest-stress.json` — docs-contract `@stress-N` names and metadata.
- `nextest-ignored-message.json` — forward-compatible ignored event with
  `message` plus a `reason` that must not become ignored text.
- `nextest-ambiguous.json` — lib and bin with the same `crate::binary`
  prefix for catalog-based ambiguity resolution / fail-closed behavior.
- `coverage-llvm.json` — a minimal `cargo llvm-cov --json` export sample for
  the coverage summary parser (pre-existing hand-written sample).
