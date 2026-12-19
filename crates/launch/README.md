# Engine launch

`crates/launch` is the stack-independent run system behind Engine's plan, supervision, preview and recovery. It knows how to propose commands from common project files, validate and fingerprint a plan, start its processes in supervised groups, allocate ports, wait for readiness, keep bounded logs and stop only what Engine owns. It does not contain framework or runtime adapters.

The milestone plan is [M2](../../docs/superpowers/plans/2026-12-19-m2-run-system-and-preview.md). The user-visible workflow is described in the [root README](../../README.md); the desktop and preview surfaces are in the [UI README](../../ui/README.md).

## Run plans

`RunPlan` is a serializable DAG of executable work:

- `nodes` with stable ids, labels, `RunCommand` (`program` and separate `args`), `cwd`, environment additions, `PortSpec`s, `ReadinessCheck`s, `dependsOn`, ownership and `PlanEvidence` file/line entries;
- optional `prep` commands that must finish before any node starts;
- an optional preview target (`nodeId`, port name, path);
- `PlanSource` (`generic_launcher`, `compose` or `manual`), detection and confirmation fingerprints, and timestamps.

`validate_plan` checks the command shape, node ids, dependency edges/cycles, port and readiness references, duplicate port names, preview target and evidence shape before a plan can be saved or started. `plan_fingerprint` is SHA-256 over the executable plan fields; metadata and evidence are not executable and are excluded. A confirmed plan records the same fingerprint. Editing a plan, or detection producing a different executable fingerprint, invalidates the confirmation and requires an explicit renew. Saved edits are never overwritten by later detection.

## Detection

`detect_run_plans` is read-only and never executes a proposed command. It reads `package.json` scripts (with the lockfile-selected package manager and preparation for install/build), `README.md` commands/ports, Compose files when a compatible Docker CLI is available, Makefile targets and Dockerfile `EXPOSE`/`CMD`. Every proposed node command, port and readiness has file/line evidence. A README command is not duplicated when a package candidate already supplies the same command. Ambiguous or invalid detections produce warnings instead of a silent guess. Detection and plan inspection never require a Docker daemon.

## Supervision

`SupervisedSession` starts nodes in dependency order in their own process groups:

- preferred ports are reserved or replaced with an ephemeral free port, then injected through each port's environment variable (`PORT` by default);
- readiness supports TCP, HTTP status, log-pattern and process checks with per-check timeouts; the overall start is bounded and a pending prep is bounded;
- each node owns a bounded log ring (200 lines), including stdout/stderr and readiness output;
- a crash stops and reports transitive dependents, records the exit state/error, and allows a single-node restart that replaces only that node; a healthy manual restart does the same;
- stop walks the dependency graph in reverse and terminates each group with SIGTERM, a bounded grace and SIGKILL; log tails remain available for the failure report;
- one active session is allowed per Engine. Node snapshots expose state, pid, ports, readiness, error, exit code and restartability.

Node processes receive only their session environment plus their plan environment: `ENGINE_SESSION_ID`, `ENGINE_OTLP_ENDPOINT`, `ENGINE_OTLP_TOKEN` and allocated port variables. There is no shell in the launch path; programs and arguments are exec'd separately. Tests use fake Node servers and fake Compose/Docker executables and never require a Docker daemon.

## Ownership and recovery

Every started node writes a per-node session record with pid, process group, process start time, cwd, program and the session id. Cleanup verifies the session environment marker and the recorded pid/pgid/start time/cwd before signalling anything; argv[0] is not trusted because a shell or wrapper can legitimately exec a different program. Only verified session-owned groups are signalled.

Compose services already running before the session are recorded as pre-existing and are never stopped; Engine only stops services it created for the plan. A second Engine using the same data directory is rejected by the data-directory instance lock. Engine startup cleans verified stale records and marks interrupted session rows; a normal stop cleans the session's records, including an in-flight Engine terminal command, so no Engine-owned process or record is left behind. This is the recovery contract for crash and kill-and-restart tests.

## Terminal commands and logs

The Engine terminal is a one-shot command runner, not an interactive shell or PTY. The UI submits `program` and `args` separately; the Engine starts the program directly with the active session environment and the project root as cwd. It waits for completion, captures the bounded output ring and records a `Command` Action with a root `Process` step, exit code, duration and bounded output. Environment values are never included in the Action, the terminal result or capability DTOs.

Supervised node logs are exposed through a polling command (`session_logs`) that reads each node's ring; logs are not streamed over IPC. The log ring, the terminal output and readiness tails are bounded. A long-running terminal command can be terminated by stopping the session or closing the Engine; the stop path cleans its session record.

## Current limits

- No JVM, Spring, React, Node or other runtime/framework adapter and no cloud-side mapping; no OTLP protobuf/gRPC ingest; OTLP JSON/HTTP only.
- No interactive PTY, shell, job control or terminal resize. Program arguments are not parsed through a shell.
- Detection covers package scripts, README commands/ports, Compose, Makefile and Dockerfile; it does not install toolchains, execute repository-supplied replacements or resolve every launcher.
- There is no general autostart/cron, process supervisor across Engine restarts, log persistence beyond the session, log streaming or external browser capture. One active session and one active project at a time.
- Compose is detected only with a compatible Docker CLI; the tests use a fake Docker binary and do not require a daemon.
- Routing/readiness support is intentionally explicit; ports are selected by the supervisor and exposed through the node snapshot.

## Tests

The crate has focused `plan`, `detect`, `compose_ownership` and `supervisor` integration tests. The Engine suites add first-run confirmation and edit invalidation, changed-detection reporting, manual plan reuse, dependency/session env, single-instance locking, session history and interrupted-session cleanup. The web-sql and generic browser end-to-end tests start detected plans and drive real browser Actions; the Engine `capabilities` test covers applied preview/recorder/OTLP states and the terminal command path. The desktop command tests cover capability, plan, session-log and terminal IPC without exposing session environment.
