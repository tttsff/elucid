# Live TypeScript verification — 2026-12-26

- Installed user-local `typescript-language-server` 6.1.0 and compatible
  `typescript` 5.9.3 under `~/.local/share/elucid-lsp`; command link:
  `~/.local/bin/typescript-language-server`.
- TypeScript 7.1.2 was rejected because it does not provide the `tsserver.js`
  expected by this language-server release; 5.9.3 is the tested compatible pin.
- `crates/languages/tests/editor_live_typescript.rs` starts a real server via
  `EditorSession`, opens an isolated strict TypeScript project, verifies a real
  type diagnostic and a completion containing `toString`, then shuts down.
- The test also exercises `workspace/configuration`; the editor actor now
  forwards server-request params to the shared configuration handler.
- Run with:
  `ELUCID_LIVE_TYPESCRIPT=1 ELUCID_TYPESCRIPT_LANGUAGE_SERVER=/home/elam/.local/bin/typescript-language-server ENGINE_LSP_OWNER_LEDGER=/tmp/elucid-live-lsp-owners.json cargo test -p engine-languages --test editor_live_typescript`
- Result: PASS (TypeScript 5.9.3, language-server 6.1.0).
