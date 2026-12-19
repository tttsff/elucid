# Engine UI (M0)

The desktop web UI for Engine's M0 walking skeleton. It is a React 19 + Vite + TypeScript app styled with Tailwind CSS v4 and vendored shadcn/ui components on Base UI primitives. Geist and Geist Mono are bundled locally.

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

`open_project`, `start_manual`, `stop_session`, `list_actions`, `get_story`, `read_source`, `open_external`.

Requests and responses use the camelCase/snake_case shapes in `src/types.ts`. During browser-only development the Tauri invoke bridge is absent, so the UI will report command errors; use the desktop shell for a real session.

M0 is an internal walking skeleton, not the final product UI. The design spec and root README describe the roadmap.
