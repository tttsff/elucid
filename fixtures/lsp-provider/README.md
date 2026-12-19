# LSP provider fixture

This source-only fixture is read by the grammar provider and by the controlled
`engine-lsp-test-server` peer. The peer scans top-level `export interface`,
`export function` and `export class` declarations, resolves same-name
references, and provides a deterministic call/type/hover scenario for tests.

It is not a real TypeScript project or language-server test. Tests copy it to a
temporary project when they need isolation. The Engine data directory, never
this fixture, is passed as an excluded root.
