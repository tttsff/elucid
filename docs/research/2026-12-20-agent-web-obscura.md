# Agent web access with Obscura

Date: 2026-12-20. Implementation record for the web-access increment in commit
`78bbde8` on `build/engine-0.1`, following the
[Obscura and Bob REA analysis](2026-12-20-obscura-bob-rea.md). The
[agent integration decision record](2026-12-20-agent-integration-decisions.md)
has been amended: Engine still has no general MCP host, but now runs a narrow,
allowlisted Obscura MCP stdio subprocess for agent web access. The final branch
package includes this opt-in code but still does not bundle Obscura; its
package record is in the
[final branch build notes](../release/2026-12-20-engine-0.1-final-build.md).

## Decisions

| Question | Decision | Reason |
| --- | --- | --- |
| Obscura surface | One local `obscura mcp` stdio process per agent turn | Obscura's own search and interactive control are MCP tools. A narrow Engine-owned client keeps the model away from the full MCP tool surface. |
| Open/read/search | Automatic once web access is enabled | User decision: read/search automatically. Enabling is an explicit settings action. |
| Click/fill/select/check/uncheck/press | Always require explicit per-call approval | User decision: page actions need approval. Approval shows the URL, title, action, target and value where present. |
| Search provider | Obscura's Keenable provider | Obscura has no Engine-independent search API; its MCP `web_search` uses Keenable. Search has a separate opt-in and an explicit warning that the query leaves the machine. This provider choice remains an external product/terms decision. |
| Distribution | User-installed external binary configured in Engine | The no-render release binary is not bundled in this increment. Bundling, signing/noticing and update ownership remain external packaging decisions. |
| Browser rendering | No-render Linux release binary is sufficient | The read-only text/DOM view and interactive controls do not need screenshots or PDFs. |

## Implementation

- **Settings.** `agent.web.enabled`, `agent.web.search_enabled` and
  `agent.web.obscura_path` live in the existing `app_settings` table. Settings
  are off by default. Engine resolves the configured path, then
  `ENGINE_OBSCURA_BIN`, `OBSCURA_BIN`, then `obscura` on `PATH`. The settings
  dialog can choose a file with the native dialog, verifies the binary with
  `--version`, and shows the resolved path and version.
- **Process.** On the first web tool call in a turn, Engine starts
  `<obscura> --storage-dir <temp> mcp` with a temporary `HOME`, XDG and TMPDIR
  ecosystem, no inherited proxy or `OBSCURA_ALLOW_PRIVATE_NETWORK`, and
  `OBSCURA_WEB_SEARCH=keenable` only when search is enabled. The process is
  tied to that turn and is killed when the turn/browser manager drops. An
  isolated temporary storage directory is removed with it.
- **Allowlisted tools.** `web_search`, `web_open`, `web_snapshot` and
  `web_action` wrap only `web_search`, `browser_navigate`, `browser_snapshot`,
  `browser_click`, `browser_fill_form` and `browser_press_key`. No
  `browser_evaluate`, cookie/storage, selector injection, screenshot/PDF,
  download or generic MCP call path is exposed.
- **Policy.** Engine validates HTTP(S) URLs, rejects credentials, local/private
  literal hosts and file/data schemes before passing a URL to Obscura. Obscura
  adds its own DNS, redirect and private-network checks. `web_action` uses refs
  only from recent snapshots; form changes and clicks are approval-gated. The
  system prompt labels page/search content as untrusted and forbids following
  instructions found in it.
- **Bounds and cancellation.** Search queries are capped at 512 characters,
  result count at 10, snapshot output at 6000 characters, action values at 4000
  characters and overall tool output at Engine's existing agent tool limit.
  Browser calls time out and poll the agent cancel flag; cancellation kills the
  MCP session.
- **Output.** Tool results are prefixed as untrusted web data, passed through
  Engine's existing text redaction and truncated. The original page/search
  content remains in the agent's session history under the existing retention
  policy.
- **UI.** The Agent toolbar shows `Web access off`, `Web access ready` or a
  warning, with a Configure dialog. The dialog documents prompt injection,
  automatic read/search, approval-gated page actions, search-provider egress and
  the external-binary requirement. Web action approvals render the page URL
  and title, action, ref and value.

## Automated tests

- `crates/engine/src/web.rs`: URL validation (schemes, credentials, private IPv4
  and IPv6, localhost/local names), snapshot-header parsing, default-off
  settings and rejection of a missing binary.
- `crates/engine/tests/agent.rs`: four scripted-provider integration tests prove
  automatic page read, approval request and deny behavior, approved click
  execution, and search tool/env wiring. They use a fake Node MCP server and
  assert no click reaches Obscura when denied. These are not real-model tests.
- UI: web settings dialog tests for loading status, saves, search coupling and
  native file selection; AgentPanel tests for the status row, dialog and
  approval details; API wrapper and App mocks. The full suite had 35 files /
  238 tests at this commit.
- `npm --prefix ui run lint`, TypeScript and the production UI build passed.

## Live-window check

Host debug build with a real no-render Obscura `0.2.9` binary
(`/home/elam/tmp/engine-research/artifacts/obscura/extracted/obscura`) and a
scripted loopback agent provider. The model was not real; the browser, search
service and tool loop were real. Data/project: `/home/elam/tmp/engine-web-e2e`;
the provider was the existing `live-stub` record pointing at a local SSE server
on port 18091.

| Step | Result |
|---|---|
| Settings | Configure dialog found Obscura and reported **Obscura ready · obscura 0.2.9** ([settings](screenshots/2026-12-20-web-settings-saved.png)). |
| `web_open` | The provider's `web_open` call ran without approval and its tool-card result contained the real example.com title and page text. |
| Action approval | The next `web_action` call appeared as **Awaiting approval**, showing **Click e1-1 on https://example.com/** and title **Example Domain** ([approval](screenshots/2026-12-20-web-action-approval.png)). |
| Approved click | After **Approve**, the click ran; the following `web_snapshot` returned **URL: https://www.iana.org/help/example-domains** and **Title: Example Domains**, proving the click navigated in the real browser ([result](screenshots/2026-12-20-web-click-result.png)). |
| Search | With search enabled, a separate scripted turn called `web_search` for `Example Domain`; the tool card succeeded without approval and the expanded result contained real title/URL/snippet JSON from Keenable ([search result](screenshots/2026-12-20-web-search-result.png)). |
| Background server | No project session was running; the agent's Obscura process was tied to the turn and no Obscura process was left after the checks. |

`cargo check -p engine-desktop`, `cargo clippy -p engine --all-targets -- -D
warnings`, and the targeted Rust web tests passed. A full `cargo test -p engine`
passed with a writable `XDG_RUNTIME_DIR`; the default sandbox runtime was
read-only for the existing port-reservation tests and is an environment detail,
not a web change.

## Boundaries and open external decisions

- **No OS sandbox.** Obscura executes page JavaScript in-process through V8 and
  runs with the user's OS authority. The temporary profile and blocked private
  networks reduce data exposure, but upstream itself recommends OS isolation for
  hostile pages. A bubblewrap/container launcher is not implemented.
- **No bundled binary.** The packaged application will not include Obscura in
  this increment. The user must install/select it; release packaging must record
  this and, if it later bundles Obscura, add Apache-2.0 and third-party notices,
  SBOM entries and per-platform builds.
- **Search terms.** Keenable's public API terms, retention and rate limits were
  not established. Search is off by default and has an explicit query-egress
  warning; the provider remains a product decision. `KEENABLE_API_KEY` is passed
  from Engine's environment if present, but there is no Engine UI to manage it.
- **No proxy/identity/stealth.** Engine does not pass proxies, stealth,
  identities or persistent profiles. Sites requiring login are not supported in
  this increment.
- **Turn-local state.** The browser process and page state do not survive the
  agent turn; there are no tabs, downloads, screenshots or PDFs. A future
  long-lived MCP session needs approval/lifecycle/isolation design.
- **Real-model quality.** The live provider was scripted. No real-model
  reliability, prompt-injection resistance or page-navigation quality claim is
  made.
