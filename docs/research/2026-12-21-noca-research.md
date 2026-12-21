# NVIDIA NOCA (Open Computer Agent) — research for an Elucid editor phase

Date: 2026-12-21. Status: research/scope only; no NOCA product code is
implemented and no NOCA/OpenShell/image/model artifact is bundled. The user
directed on 2026-12-21 that NOCA be implemented with the rest of the program
and in the Elucid editor. It is phase 8 of the
[program design](../superpowers/specs/2026-12-21-elucid-workspace-program-design.md),
before final local verification/packaging; remote access moves to deferred
phase 10.

## Source inspected

- Repository: <https://github.com/NVIDIA/NOCA>
- Commit at inspection: `532a0fc983640b6540d47e6d6e0007792c27620c`
  (shallow clone under `/home/elam/tmp/noca-reference`; not part of this
  worktree).
- License: NVIDIA-authored project code is Apache-2.0 (repository `LICENSE`,
  `NOTICE`). Third-party components retain other terms; the repository ships
  `THIRD_PARTY_NOTICES.md`, per-component license files and
  `THIRD_PARTY_DEPENDENCIES.csv`. The agent image's shared package notices
  include GPL/LGPL and other per-component terms. Retrieved images, release
  archives, OpenShell and model/provider services have separate terms and are
  not distributed by NOCA; the project disclaims responsibility for them.
- Research paper cited by the project: <https://arxiv.org/abs/2612.29645>.

## What NOCA is

The project describes itself as an experimental toolkit for research on secure
computer use by AI agents across desktop applications, browsers and terminals.
Its main components are:

- a **Go CLI** that creates/manages target VMs and OpenShell agent sandboxes,
  routes model-provider requests and starts/monitors tasks;
- a **Python agent** (Pydantic AI) running inside an
  [OpenShell](https://github.com/NVIDIA/OpenShell) sandbox, with planner,
  executor and assessor roles;
- **VM services** over HTTPS on a separate target machine, giving the agent
  screen, browser and terminal control through the target user's session;
- a model router that keeps provider credentials out of the sandbox.

Targets can be provisioned with Multipass or use the operator's own machine
over SSH. The model endpoint is OpenAI-compatible and planning/execution roles
can use different endpoints; no model weights are bundled. The toolkit exposes
tool approvals and input requests, recorded task state/events for inspection,
MCP tools, and a no-model "Lite" direct-controller mode. It is documented as an
experimental research toolkit, not an end-user desktop editor.

## What it is not

- It is not a CodeMirror/LSP editor, a plugin, or a UI for Elucid; it has no
  editor surface to adopt as-is.
- It is not a self-contained app: running a task requires a Go CLI, Python
  agent runtime, OpenShell sandbox, target VM(s), container images and a model
  endpoint, with optional credentials/network access.
- It does not make an agent safe merely by running in a sandbox: the README and
  paper frame security controls, approvals, credential separation and
  isolation as research subjects. Elucid must not describe its existing
  approvals as OS-level sandboxing.

## Integration decisions that need their own spec

The NOCA phase is deliberately a separate spec, not an extension of phase 2 or
the existing Agent tool list. The spec must first decide the integration
boundary:

1. **Optional external NOCA runtime adapter.** Elucid exposes NOCA's CLI/protocol
   and task events in a Computer Use/Agent view, with target/model setup and
   approval/audit surfaces. The user installs/provides NOCA, OpenShell, targets
   and images; Elucid does not silently download or bundle them. Pros: uses the
   research project's evolving agent/target stack and licence boundaries;
   cons: external prerequisites, Go/Python/containers, version/protocol drift,
   and a large optional feature footprint.
2. **Native/hybrid Elucid implementation.** Implement selected NOCA
   capabilities in Engine (e.g. model routing, planner/executor/assessor,
   desktop/browser/terminal tools, approvals/traces), or combine an Engine
   client/operator UI with some upstream components. Pros: deeper integration
   with Elucid's Agent, evidence, terminal and daemon; cons: much more code,
   safety/security burden, target-service and model-tool maintenance, and a
   larger licence/supply-chain surface.
3. **Selected capability only.** Integrate one well-bounded piece (for example
   a computer-use tool adapter or target manager) and defer the rest. This must
   not be described as "NOCA implemented" if it is a narrow subset.

The spec must also settle:

- **Target/sandbox lifecycle:** Multipass vs SSH vs another target provider;
  isolated target vs the user's own host; OpenShell sandbox boundaries;
  filesystem/network controls; cleanup after runs; how (if at all) this relates
  to the phase 6 Elucid session daemon.
- **Security and approvals:** threat model for computer-use agents,
  least-privilege tools, per-action approvals and input requests, credential
  separation (model keys outside sandbox and Elucid), target image/release
  verification, redaction/retention of screenshots and traces, explicit
  opt-in, no host control by default, no public listener/cloud relay by
  default. NOCA must not bypass Elucid's approval policy or project guards.
- **Model/provider UX:** OpenAI-compatible endpoints and local models where
  practical; budgets; provider selection for planner/executor/assessor;
  secrets storage and redaction; no bundled models.
- **Editor/agent UX:** how Computer Use/NOCA appears in Elucid's Agent/editor
  (target setup, task prompt, plan/execute/assess progress, approvals/input,
  live trace and final evidence), relationship to Agent Skills/memory,
  session/story evidence and the plugin SDK, and cancellation/recovery.
- **Licensing and packaging:** Apache-2.0 obligations for NVIDIA code,
  third-party notices, images/releases, optional Go/Python/OpenShell runtime
  requirements, SBOM and clean-install tests. No external artifacts may be
  silently downloaded.
- **Remote separation:** NOCA target connectivity is not Elucid remote access.
  Phase 10 remote clients stay deferred and must not be added implicitly to
  NOCA. Neither phase may create a network listener/relay by default.
- **Validation:** protocol/adapter and policy tests with mocks, approval/audit
  tests, isolation tests, a live task on an isolated target, model/provider
  tests, licence/SBOM evidence and package checks.

## Preliminary recommendation

Treat phase 8 as a separate, security-reviewed feature and start its spec with
a feasibility comparison of the three integration options above. If the user
wants full NOCA behaviour quickly, an optional external-runtime adapter is the
smallest path and keeps the upstream licence/runtime separate; it must still
be integrated deeply enough into Elucid's Agent approvals, evidence and target
lifecycle to be useful. A native/hybrid implementation should be a deliberate
follow-up decision, not an accidental result of copying files from the
repository. No code or artefact should be added until that comparison and the
user's spec approval.

## Sources

- [NVIDIA/NOCA repository](https://github.com/NVIDIA/NOCA) and its README at
  commit `532a0fc` (components, architecture, model routing, approvals, MCP,
  Lite mode, target/sandbox prerequisites).
- [NOCA LICENSE](https://github.com/NVIDIA/NOCA/blob/main/LICENSE),
  [NOTICE](https://github.com/NVIDIA/NOCA/blob/main/NOTICE),
  [third-party notices](https://github.com/NVIDIA/NOCA/blob/main/THIRD_PARTY_NOTICES.md)
  and per-component/agent-image licence files (Apache-2.0 NVIDIA code; other
  third-party terms).
- [NOCA paper](https://arxiv.org/abs/2612.29645) (research framing).
- [NVIDIA OpenShell](https://github.com/NVIDIA/OpenShell) (sandbox referenced by
  NOCA; separate project/licence).
- [NOCA security policy](https://github.com/NVIDIA/NOCA/blob/main/SECURITY.md).
