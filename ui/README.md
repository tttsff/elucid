# Engine UI (0.1 development)

The desktop web UI for Engine's M0–M1C development. It is a React 19 + Vite + TypeScript app styled with Tailwind CSS v4 and vendored shadcn/ui components on Base UI primitives. Geist and Geist Mono are bundled locally. It includes the M0 Story/Preview/Code flow, the M1B Index report, background status polling and Code/Structure navigation, and the M1C Language servers panel in the Index dialog.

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

`open_project`, `start_manual`, `stop_session`, `list_actions`, `get_story`, `read_source`, `open_external`, `index_status`, `index_report`, `rebuild_index`, `cancel_index`, `delete_index`, `set_include_excluded`, `language_servers`, `set_language_server`, `structure_overview`, `file_outline`, `symbol_context`.

Requests and responses use the camelCase/snake_case shapes in `src/types.ts`. During browser-only development the Tauri invoke bridge is absent, so the UI will report command errors; use the desktop shell for a real session.

This is still a development UI, not the complete 0.1 product. The Language servers panel is the functional M1C surface inside the Index dialog; the M1D search overlay, syntax highlighting, AI controls, a full settings sheet and the final keyboard keymap remain later work. The design spec and root README describe the roadmap and current boundaries.
