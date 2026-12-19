# Engine UI (0.1 development)

The desktop web UI for Engine's M0–M1D development. It is a React 19 + Vite + TypeScript app styled with Tailwind CSS v4 and vendored shadcn/ui components on Base UI primitives. Geist and Geist Mono are bundled locally. It includes the M0 Story/Preview/Code flow, the M1B Index report, background status polling and Code/Structure navigation, the M1C Language servers panel in the Index dialog, and the M1D keyboard-first search overlay with on-device model setup and coverage status.

## Commands

From this directory (or with `npm --prefix ui` from the repository root):

```sh
npm ci
npm test -- --run
npm run build
npm run lint
npm run dev
```

`npm run build` runs TypeScript project checks and then Vite. The production assets are written to `ui/dist` and are embedded in the Tauri desktop shell by the `engine-desktop` crate.

## Runtime contract

The UI calls these Tauri commands through `src/api.ts`:

`open_project`, `start_manual`, `stop_session`, `list_actions`, `get_story`, `read_source`, `open_external`, `index_status`, `index_report`, `rebuild_index`, `cancel_index`, `delete_index`, `set_include_excluded`, `language_servers`, `set_language_server`, `structure_overview`, `file_outline`, `symbol_context`, `search`, `search_status`, `prepare_search_model`, `use_search_model_directory`.

Requests and responses use the camelCase/snake_case shapes in `src/types.ts`. During browser-only development the Tauri invoke bridge is absent, so the UI will report command errors; use the desktop shell for a real session.

Search is available from the top-bar **Search project** button, `Ctrl/Cmd+K`, or `/` outside text fields. The overlay autofocuses the query, supports Hybrid/Literal/Regex modes, arrow-key result navigation, Enter to open code and Escape to close; results load the Code tab at the matching path and line. The model panel reports download/verification/embedding state, license and source, can prepare the on-device EmbeddingGemma 2 model, and accepts a verified local model directory. Search stays usable without a model (lexical fallback), and the UI reports the coverage and warnings honestly.

This is still a development UI, not the complete 0.1 product. The M1D search overlay is now the functional search surface alongside the Index report and Language servers panel; AI controls, a full settings sheet, final packaging and the remaining 0.1 work remain later. The design spec, plan and root README describe the roadmap and current boundaries. Search chunking, the model artifact and the retrieval evaluation are documented in the [search README](../crates/search/README.md).
