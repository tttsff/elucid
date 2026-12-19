# web-sql reference fixture

A deliberately small React + Node + SQLite application used by Engine's M0 walking skeleton. It has one button, one API request, one database query, and one trace.

The browser code has **no Engine-specific instrumentation**. The only tracing code is hand-written, minimal W3C `traceparent` parsing and OTLP/HTTP JSON export inside `server.mjs`; it exercises Engine's evidence path and is not a runtime adapter.

## Requirements

- Node 24 or newer (`node:sqlite` is used; CI pins Node 24)
- npm
- Chromium installed for Playwright (`npx playwright install chromium`)

## Build and run

```sh
npm ci
npm run build
npm start
```

`npm start` listens on `127.0.0.1:8787` by default. Set `PORT` to choose another port. The server serves the built React app from `dist` and exposes:

- `GET /api/orders/1` — runs a real `node:sqlite` query against the seeded in-memory `orders` table and returns `{ id, item, total }`
- static `dist` files and their source maps

The standalone browser check starts the server on an ephemeral port, waits for `/`, runs `e2e/click.mjs`, and stops the server:

```sh
npm run test:e2e
```

The scripts do not install browsers. Run `npx playwright install chromium` first (CI does this before the test). A successful run prints `ok`.

## What it proves

- `web/src/App.tsx` is a function component with a `Load order` button. Clicking it calls `fetch('/api/orders/1')` and displays the returned total in the `data-testid="order-total"` element.
- Vite builds the React app with `build.sourcemap: true`; external `.js.map` files are emitted next to the bundles.
- When Engine launches the server, Engine provides:

  | Variable | Meaning |
  | --- | --- |
  | `PORT` | Port the fixture must listen on |
  | `ENGINE_SESSION_ID` | Engine session id |
  | `ENGINE_OTLP_ENDPOINT` | OTLP/HTTP JSON ingest URL |
  | `ENGINE_OTLP_TOKEN` | Bearer token for the ingest URL |

- If both `ENGINE_OTLP_ENDPOINT` and `ENGINE_OTLP_TOKEN` are present, the server exports a server span (kind `2`) with a DB child span (kind `1`, `db.system`/`db.statement`, source attributes). Export failure is logged and never changes the API response. Without those variables the fixture runs completely standalone and does not export.
- The server span takes its trace id and parent span id from the W3C `traceparent` request header when present. Engine's recorder sends the trace context only to the preview proxy in an origin-bound URL prefix; the proxy removes that prefix and adds `traceparent` to the same-origin upstream request. A cross-origin redirect therefore never carries `traceparent`. The DB span is a child of the server span.
- Resource attribute `service.name` is `fixture-web-sql`.
- The `code.filepath`/`code.lineno` source attributes point at the API handler and at the SQL call in `server.mjs`. Their line numbers are kept in the `SERVER_SOURCE_LINE`/`SQL_SOURCE_LINE` constants near the top of the file; update both constants if those lines move.

## Layout

| Path | Purpose |
| --- | --- |
| `web/index.html` | Vite entry document |
| `web/src/main.tsx` | React mount |
| `web/src/App.tsx` | `Load order` button and total |
| `web/src/styles.css` | Local-only fixture styling |
| `vite.config.ts` | React plugin, `web` root, `dist` output, source maps |
| `server.mjs` | Static server, SQLite API, minimal traceparent/OTLP logic |
| `e2e/click.mjs` | Playwright browser check against any URL |
| `e2e/standalone.mjs` | Starts the server on a free port, runs the click check, stops it |

`node_modules/` and `dist/` are ignored by the repository.
