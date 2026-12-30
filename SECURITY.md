# Security Policy

## Supported versions

The latest release on the `main` branch receives security fixes.

## Reporting a vulnerability

Please **do not** open a public issue for security problems. Use GitHub's
private vulnerability reporting on this repository (Security → Report a
vulnerability) and include:

- affected version and platform (Linux/macOS),
- steps to reproduce or a proof of concept,
- impact and any suggested fix.

You can expect an initial response within a few days. Please give us a chance
to ship a fix before public disclosure.

## Security model (short)

- Elucid runs locally. Project source, evidence, prompts and model files stay on
  the machine unless you explicitly connect a remote AI provider.
- API keys are stored in the OS keychain when available (otherwise held only
  for the running session) and are never written to the database, logs or
  diagnostics exports.
- Remote AI endpoints require an explicit per-send consent with a preview of
  the redacted evidence; captured request values are off by default and redacted
  at capture time.
- Model downloads from Hugging Face are pinned to a revision and verified with
  sha256 before use.
