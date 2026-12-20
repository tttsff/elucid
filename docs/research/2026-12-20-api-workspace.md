# Native API workspace, OpenAPI docs and keychain fix

**Date:** 2026-12-20  
**Worktree:** `/home/elam/Developer/engine/.worktrees/engine-0.1`  
**Branch:** `build/engine-0.1`  
**Status:** implemented, tested and live-checked on a host debug build. Package
and clean-install verification for this increment is recorded in the
[final branch build note](../release/2026-12-20-engine-0.1-final-build.md).

## Scope

This increment adds the first-party API workspace requested for the editor:

- a native Rust HTTP runner in the new `crates/http` crate (`engine-http`);
- a project workspace file at `.engine/api/workspace.json`;
- collections, requests, one variable set and OS-keychain-backed secret
  variables;
- a prepare → approval → execute flow with per-origin/address-class grants;
- redacted, metadata-only history and trusted-origin management;
- OpenAPI 3.0/3.1 request import;
- read-only OpenAPI 3.x and Swagger 2.0 documentation rendered with RapiDoc;
- an API workspace UI inside the Code workspace, expanding across the Story and
  Code regions while the API tab is active.

The research basis is the
[API client and OpenAPI research](2026-12-20-api-openapi-research.md). This
record records what was actually built, including the places where the
implementation departs from the recommendation.

## Implementation

### Native runner and policy

`crates/http` accepts only `http` and `https`, rejects URL credentials and
fragments, allows GET/POST/PUT/PATCH/DELETE/HEAD/OPTIONS, caps request bodies at
1 MiB, response bodies at 10 MiB, URLs at 8192 bytes and headers at 100 entries.
It refuses transport headers such as `Host`, `Connection` and `Transfer-Encoding`,
disables redirects and proxies, pins DNS resolution for the request, and
classifies every resolved address. Metadata, link-local, unspecified, multicast,
broadcast, reserved and documentation addresses are hard-denied. Public,
private, loopback and shared address classes determine whether an origin needs
approval.

The Engine module wraps this runner in a prepare/approve/execute state machine.
Approval is per origin and address class, stored in app settings under a hash of
the canonical project root, and exposed as trusted origins in the History view.
Prepared requests have a five-minute lifetime, a bounded map and no implicit
approval.

### Workspace and secrets

The project file is Engine JSON:

```json
{
  "version": 1,
  "collections": [ /* requests */ ],
  "variables": [ /* non-secret values, or secret name with a null value */ ]
}
```

This is a deliberate simplification of the research recommendation of
OpenCollection YAML. A first-party JSON document was smaller to implement,
keeps the workspace scoped to Engine, and avoids claiming OpenCollection import
or interoperability that is not present. There is one variable set, not named
environments. `{{name}}` placeholders are substituted in the URL, headers and
body. Unresolved non-secret and secret variables both fail preparation with an
explicit error instead of silently sending an empty value.

Secret variables are stored in the OS keychain under service `dev.engine.api`
and an opaque `{project-hash}:{variable}` key. Their values never enter the
workspace file, the history, or the webview's workspace view. Requests that
would write a literal value to a sensitive header (`Authorization`,
`Proxy-Authorization`, `Cookie`, `Set-Cookie`, `X-API-Key`, `API-Key`,
`X-Auth-Token`) are rejected at workspace validation; the UI warns before save.

History keeps request metadata, a redacted URL, status, duration and response
byte count only. Request/response bodies, headers and resolved variables are not
stored. A previous prepared request is not reused after the draft changes.

### Keychain bug found during the live check

The first live run reported a keychain secret as **Stored**, then changed to
**Session only** after saving the workspace. The cause was a real packaging
mistake: `keyring = "3"` had no backend features enabled, so `keyring 3.6.3`
selected its in-memory mock store on every platform. The mock keeps an entry only
for the lifetime of the `Entry` value, so a second `Entry::new` did not see it.

The fix enables the native backends in
[crates/engine/Cargo.toml](../../crates/engine/Cargo.toml):

```toml
keyring = { version = "3", features = [
  "apple-native", "windows-native", "sync-secret-service", "crypto-rust",
] }
```

On Linux this uses the D-Bus Secret Service. On macOS and Windows it selects the
platform keychain. When the keychain is unavailable, the process-local fallback
remains and the UI reports **Session only**. The existing AI-key path uses the
same crate and benefits from the same fix. This also adds a direct runtime
dependency on D-Bus; package dependencies were updated accordingly (see the
[final branch build note](../release/2026-12-20-engine-0.1-final-build.md) for
the packaged verification).

### OpenAPI import and docs

OpenAPI 3.0/3.1 YAML and JSON are accepted. Local `$ref`s are resolved; any
external `$ref` rejects the document. The importer generates saveable requests
with method, path/query/header/cookie parameters, security placeholders, JSON,
form-urlencoded and text bodies, and returns a report with skipped items,
warnings and missing variables. Generated requests are validated by the same
workspace checks as hand-written requests before import succeeds. An OpenAPI
operation with a sensitive example header is never generated with a literal
token; it uses a placeholder.

Swagger 2.0 documents are rendered as documentation but are not imported. The
UI shows the support boundary in the docs summary and disables Import for
Swagger.

The docs renderer is **RapiDoc 15.2.1** (MIT), loaded lazily as a 737 kB
minified / 201 kB gzip chunk. The research recommended Scalar subject to a
CSP/isolation spike; that spike was not completed, so the conservative fallback
was used. RapiDoc is configured with Try-it, authentication, server selection,
spec URL/file loading/download, mock server and MCP disabled. Engine rejects
external `$ref`s. Documentation links open through a dedicated Tauri command
that permits only HTTP(S) URLs without credentials. The renderer is themed from
Engine's CSS tokens and follows the app's dark/light/contrast theme.

### UI

The Code workspace gained an **API** tab and a top-bar API button. While the API
tab is active, the Observed Story region is hidden and the Code/Source region
takes the remaining width; the Code pane cannot be collapsed in that state. The
API workspace contains Client, OpenAPI docs and History views, a collections and
requests sidebar, non-secret and secret variable editing, request headers/body
editing, response inspection, an explicit trust panel, and origin/history
management.

The API workspace file's unsaved state is wired into the existing window-close
and project-switch guards. A unit test with a mocked API workspace verifies the
message path.

## Automated evidence

- `cargo test -p engine-http` — 6 tests.
- `cargo test -p engine --test api` — 6 tests, covering workspace
  load/save/secret absorption, origin approval and redacted history, literal
  sensitive-header refusal, OpenAPI docs/import and unresolved variables,
  Swagger docs, and external `$ref` rejection.
- `cargo test -p engine-desktop --lib` includes a documentation-URL validation
  test.
- UI tests: 5 `ApiWorkspace` tests (create/save, approval/execute, OpenAPI
  import, secret set/clear, sensitive-header warning), an `ApiHistoryPanel` test,
  an API CodePane tab test, and an App test for the API dirty guard.
- TypeScript project build and oxlint pass; oxlint reports only the four
  pre-existing warnings.

## Live check

Environment: debug desktop builds during this increment (the final one with
the native keyring backend, RapiDoc theme bridge and Quick Open) on the host,
driven through Xvfb/Openbox on display `:98`; a fresh project at
`/home/elam/tmp/engine-api-e2e/project`; a local HTTP server on
`127.0.0.1:18092` logging headers. The project's seeded workspace used
`{{baseUrl}}/v1/pets`, `Authorization: Bearer {{token}}`, an
`X-Engine-Live` header and a secret `token`.

1. **API tab and expansion.** The top-bar API button opened the API workspace;
   Observed Story was hidden and the Code region expanded. The seeded request
   and variables were rendered.
2. **OS keychain.** Setting `token` produced **Stored** and the notice *Secret
   token stored in the OS keychain*. `secret-tool lookup` returned
   `live-token-123`. After reloading the workspace and restarting the app, the
   variable still showed **Stored** without re-entering it.
3. **Approval and send.** **Send** prepared the request and showed *Trust
   http://127.0.0.1:18092?* for the loopback destination. **Trust and send**
   executed it. The server log recorded:

   ```text
   {"method": "GET", "path": "/v1/pets",
    "authorization": "Bearer live-token-123",
    "x_engine_live": "api-workspace", "user_agent": null}
   ```

   The UI showed `200 OK`, 47 B, the JSON body and the response headers.
4. **History and trust.** History listed the redacted URL and request metadata;
   the trusted origin appeared under Approvals. Revoking it removed the grant.
5. **Secret removal.** **Clear** removed the keychain entry; `secret-tool
   lookup` then exited with no result and the UI showed **Not set**.
6. **OpenAPI docs.** Loading `openapi.yaml` rendered the RapiDoc documentation
   in dark and light themes. **Import operations** added the *Engine Live API*
   collection with `listPets` and `getPet`, added the missing `petId` variable
   and displayed the import report. Saving wrote the requests and variables to
   the workspace file without the secret value.
7. **Swagger docs.** Loading a Swagger 2.0 document rendered its one operation,
   showed the Swagger 2.0 summary and left **Import operations** disabled.

The workspace file after import and save contained the two collections and
variables `baseUrl`, `token` (secret, null) and `petId`; it did not contain
`live-token-123`.

The explicit close-window live test under Xvfb ended in the known GDK
`BadDrawable` window-teardown error rather than a clean close-guard dialog. The
dirty guard is covered by the App unit test described above; a
window-manager-clean close test was not available in this environment.

### Screenshots

- [Approval](screenshots/2026-12-20-api-approval.png)
- [Response](screenshots/2026-12-20-api-response.png)
- [Keychain status after restart](screenshots/2026-12-20-api-keychain-after-restart.png)
- [History and approvals](screenshots/2026-12-20-api-history.png)
- [OpenAPI docs, dark](screenshots/2026-12-20-api-openapi-dark.png)
- [OpenAPI docs, light](screenshots/2026-12-20-api-openapi-light.png)
- [Swagger docs](screenshots/2026-12-20-api-swagger.png)
- [Unsaved API workspace](screenshots/2026-12-20-api-unsaved.png)

## Boundaries and follow-ups

- One variable set only; multiple environments are not implemented.
- The canonical file is Engine JSON, not OpenCollection YAML; no Postman,
  Insomnia, Bruno or curl import and no OpenAPI export.
- Swagger 2.0 is documented but not imported.
- No Try-it in docs, by design. The API Client tab is the only send path.
- No OAuth2 flows/popups, request scripts/tests, collection runner, multipart
  file uploads, cookies jar or response body persistence.
- History is metadata-only and cannot rerun a request.
- No request cancellation after execution starts.
- Linux keychain persistence requires a Secret Service provider; without it
  secrets stay session-only and the UI says so. The clean rootfs used for
  package verification has no unlocked keyring, so persistence is verified on
  the host and the graceful fallback is the clean-rootfs expectation.
- RapiDoc was not compared against Scalar in a production CSP spike. The
  Scalar custom-fetch console remains a future option.
- External distribution decisions (Engine licence, AUR, macOS signing,
  Fedora/Arch clean installs, credential-requiring API tests) remain outside
  this increment.
