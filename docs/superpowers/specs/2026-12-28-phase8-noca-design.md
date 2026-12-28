# Phase 8 — NVIDIA NOCA computer-use integration

Date: 2026-12-28. Status: integration boundary selected for implementation.

## Boundary

Use an **optional external NOCA runtime adapter plus a native Elucid control
plane**. Elucid manages targets, tasks, approvals, cancellation and audit;
the external NOCA CLI/protocol remains responsible for the upstream planner,
executor, assessor, OpenShell and target services. `NOCA_BIN` or an explicit
runtime configuration is required; Elucid does not silently download or bundle
NOCA, OpenShell, images, model weights or credentials.

This keeps NVIDIA/third-party runtime and licence boundaries separate while
integrating deeply enough with Elucid's Agent approvals, evidence and daemon.
A native/hybrid implementation can be evaluated later, but is not implied by
this phase.

## Security defaults

- Computer-use targets are isolated by default; the user's own host is never a
  control target unless explicitly and separately approved.
- Every computer-use action requires an explicit approval or input decision;
  NOCA cannot bypass Elucid's existing approval policy or project path guards.
- Model/provider credentials stay outside the sandbox and outside task traces;
  screenshots, input and traces are redacted and retention-bounded.
- No public listener, cloud relay or automatic host control is created. NOCA
  target connectivity is not phase-10 remote access.
- Target images/releases and external runtimes require explicit verification
  and third-party notices/SBOM review.

## First implementation slice

1. Target registry with isolated-target and provider validation.
2. Task lifecycle, per-action approval/input decisions, cancellation and a
   bounded audit log with mock runtime tests.
3. Optional external runtime adapter and daemon/Tauri catalog commands.
4. Agent Computer Use view for target setup, plan/execute/assess, approvals and
   live trace.
5. Mock protocol/security tests, an isolated-target live check when available,
   licence/SBOM review and package evidence.

Full upstream NOCA behavior is not claimed until the external runtime and an
isolated target have passed the live acceptance gate.
