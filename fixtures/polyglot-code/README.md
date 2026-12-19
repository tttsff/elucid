# Polyglot fixture

This fixture is Engine's grammar-only acceptance project. It is scanned without
running any code and without a language server or framework adapter.

## Layout

- `web` - TypeScript browser code
- `server` - Java controller and Python service
- `config` and `infra` - YAML and HCL definitions
- `notes` - an unknown text format

## Acceptance use

The M1A library acceptance test scans this fixture directly without a browser or a
language server. The M1B index-lifecycle acceptance test copies it into a temporary
project, adds a malformed source file, a media placeholder and a vendor-ignored file,
then exercises background indexing, watched refresh, delete/rebuild and reopen
persistence. New states and fields must remain explicit in those tests rather than
being hidden by fixture-only defaults.
