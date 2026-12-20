# Engine launch

`crates/launch` is the stack-independent run system behind Engine's plan, supervision and recovery. It knows how to propose commands from common project files, validate and fingerprint a plan, start its processes in supervised groups, allocate ports, wait for readiness, keep bounded logs and stop only what Engine owns. It does not contain framework or runtime adapters.

The milestone plan is [M2](../../docs/superpowers/plans/2026-12-19-m2-run-system-and-preview.md). The user-visible workflow is described in the [root README](../../README.md); the desktop and preview surfaces are in the [UI README](../../ui/README.md).

## Run plans

`RunPlan` is a serializable DAG of executable work:

- `nodes` with stable ids, labels, `RunCommand` (`program` and separate `args`), `cwd`, environment additions, `PortSpec`s, `ReadinessCheck`s, `dependsOn`, ownership and `PlanEvidence` file/line entries;
- optional `prep` commands that must finish before any node starts;
- an optional preview target (`nodeId`, port name, path);
- `PlanSource` (`generic_launcher`, `compose` or `manual`), detection and confirmation fingerprints, and timestamps.

`validate_plan` checks the command and working-directory shape, node ids, dependency edges/cycles and preview/readiness port references before a plan can be saved or started. `SupervisedSession` additionally rejects duplicate port names at allocation; evidence shape is not a validation gate. `plan_fingerprint` is SHA-256 over the executable plan fields; metadata and evidence are not executable and are excluded. A confirmed plan records the same fingerprint. Editing an executable field invalidates confirmation, and a changed detection fingerprint requires explicit reconfirmation even when the saved executable fields are unchanged. Saved edits are never overwritten by later detection.

## Detection

`detect_run_plans` is read-only and never executes a proposed command. It reads `package.json` scripts (with the lockfile-selected package manager and preparation for install/build), `README.md` commands/ports, Compose files when the Kiri CLI is available, Makefile targets and Dockerfile `EXPOSE`/`CMD`. Candidates carry file/line or file-level evidence; Compose service ports and fallback defaults can use file-level evidence rather than a precise line. A README Compose command is translated to Kiri (Docker Compose is never selected or executed) and is not duplicated when a Compose candidate already supplies it. Ambiguous or invalid detections produce warnings instead of a silent guess. Detection and plan inspection never require a Kiri daemon or run a container command.

## Supervision

`SupervisedSession` starts nodes in dependency order in their own process groups:

- non-Compose ports are reserved with a held loopback probe listener plus a per-user advisory file lock; a preferred port is used only when it can be bound and locked, otherwise an ephemeral free port is chosen and injected through each port's environment variable (`PORT` by default); Compose uses its configured published port and never pretends an alternative was applied; a node retries on a fresh allocation when an external process wins the port after release;
- readiness supports TCP, HTTP status, log-pattern and process checks with per-check timeouts; the overall start is bounded and a pending prep is bounded;
- each node owns a bounded log ring (200 lines), including stdout/stderr and readiness output;
- a crash stops and reports transitive dependents, records the exit state/error, and allows a single-node restart that replaces only that node; a healthy manual restart does the same;
- stop walks the dependency graph in reverse and terminates each group with SIGTERM, a bounded grace and SIGKILL; log tails remain available for the failure report;
- one active session is allowed per Engine. Node snapshots expose state, pid, ports, readiness, error, exit code and restartability. Compose ownership is derived from `compose config --services` (the complete service inventory), not published ports, so services without a published port are also owned and stopped; a Compose node restart stops only its owned services before re-preparing and never reclassifies them as pre-existing.

Node processes inherit the Engine's normal environment and additionally receive `ENGINE_SESSION_ID`, `ENGINE_OTLP_ENDPOINT`, `ENGINE_OTLP_TOKEN` and allocated port variables; the session values are not written into plan files. There is no shell in the launch path; programs and arguments are exec'd separately. Tests use fake Node servers and a fake Kiri executable and never require a Kiri daemon.

## Ownership and recovery

Every started node writes a per-node session record with pid, process group, process start time, cwd, program and the session id. Cleanup verifies the session environment marker and the recorded pid/pgid/start time before signalling anything. cwd is recorded for diagnostics but not required to match because a shell can legitimately change directory; argv[0] is likewise not trusted because a wrapper can exec a different program. A record whose leader identity no longer matches but whose group is still alive is retained and reported as skipped, never silently deleted. Only verified session-owned groups are signalled.

Kiri Compose services already running before the session are recorded as pre-existing and are never stopped; Engine only stops services it created for the plan, using the complete service inventory and preserving that ownership across a node restart. A second Engine using the same data directory is rejected by the data-directory instance lock. Engine startup cleans verified stale records and marks interrupted session rows; a normal stop cleans the session's records, including an in-flight Engine terminal command, so no Engine-owned process or record is left behind. This is the recovery contract for crash and kill-and-restart tests.

## Terminal commands and logs

The Engine terminal is a one-shot command runner, not an interactive shell or PTY. The UI submits `program` and `args` separately; the Engine starts the program directly with the active session environment and the project root as cwd. It waits for completion up to a 600 s bound, captures the bounded output ring and records a `Command` Action with a root `Process` step, exit code, error, duration and bounded output. Stopping the session, or the Stop control while a terminal command is running, cancels the command through the verified session cleanup; the terminal result carries the failure reason. Environment values are never included in the Action, the terminal result or capability DTOs.

Supervised node logs are exposed through a polling command (`session_logs`) that reads each node's ring; logs are not streamed over IPC. Successful preparation logs and failure tails (bounded) are also exposed through `SessionInfo.prep_logs` and the launch error text. The log ring, terminal output and tails are bounded. A long-running terminal command is bounded at 600 s and can be stopped; the stop path cleans its session record.

## Current limits

- No JVM, Spring, React, Node or other runtime/framework adapter and no cloud-side mapping; no OTLP protobuf/gRPC ingest; OTLP JSON/HTTP only.
- No interactive PTY, shell, job control or terminal resize. Program arguments are not parsed through a shell.
- Detection covers package scripts, README commands/ports, Compose, Makefile and Dockerfile; it does not install toolchains, execute repository-supplied replacements or resolve every launcher.
- There is no general autostart/cron, process supervisor across Engine restarts, log persistence beyond the session, log streaming or external browser capture. One active session and one active project at a time.
- Compose is detected only with the Docker-compatible Kiri CLI; the tests use a fake Kiri binary and do not require a daemon. Docker itself is never selected for Compose.
- Routing/readiness support is intentionally explicit; ports are selected by the supervisor and exposed through the node snapshot.

## Tests

The crate has focused `plan`, `detect`, `compose_ownership` and `supervisor` integration tests. The Engine suites add first-run confirmation and edit invalidation, changed-detection diff and renewed-confirmation refusal, manual plan reuse, dependency/session env, single-instance locking, session history and interrupted-session cleanup. Port reservations, lock release, external-theft retry and preview-target updates are covered by supervisor tests; aggregate counters and timer-based readiness polling remain intentional limits. The web-sql and generic browser end-to-end tests start detected plans and drive real browser Actions; the Engine `capabilities` test covers applied preview/recorder/OTLP states and the terminal command path. The desktop command tests cover capability, plan, session-log and terminal IPC without exposing session environment.
