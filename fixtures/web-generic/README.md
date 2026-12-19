# Generic browser fixture

An owned, framework-light web project used by the M2 browser-recorder tests. It exercises text input and submit, SPA history navigation, a same-origin WebSocket echo, XHR, `console.error`, uncaught window errors, unhandled promise rejections, cross-origin fetch, a full-page navigation/unload, and source maps.

## Build and run

```sh
npm ci
npm run build
PORT=8788 npm start
```

The server listens only on `127.0.0.1`, serves `dist/` with an SPA fallback, handles `POST /api/customer`, and echoes WebSocket frames on `/socket`. The preview is normally opened at `http://127.0.0.1:8788/` by Engine; the detection candidate uses `package.json` `start` plus this README's port and HTTP readiness.

The browser-side source map maps the bundled JavaScript back to `web/src/main.ts`, so evidence from clicks, fetches, XHR, WebSocket construction and console errors can resolve to source.

## Recorder scenarios

`e2e/recorder.mjs` is a Playwright driver that must run against an Engine preview URL (the recorder is injected by the preview proxy):

```sh
node e2e/recorder.mjs http://127.0.0.1:<preview-port>/
```

It asserts the raw recorder contract for input grouping, SPA navigation, WebSocket open/message/close, console/window/unhandled errors, XHR, same-origin traceparent reaching the backend through the preview proxy, no traceparent on direct cross-origin fetches, no traceparent on same-origin→cross-origin fetch/XHR redirects, and the `pagehide` flush of `action_ended`. The Rust engine test runs the same script and additionally verifies the stored Actions, Steps, source resolution and malformed-event rejection.

The initial page load is not turned into a synthetic Action; a full navigation from the same preview origin does create a Load Action in the new document. Input sessions group focus/input/change/submit under one Action label and never capture values by default.

## Engine end-to-end

`crates/engine/tests/generic_browser_e2e.rs` opens this fixture, saves and confirms the detected `npm run start` candidate, starts it through `start_plan`, waits for the preview, and runs `e2e/recorder.mjs` through the Engine preview proxy. It then verifies the grouped input, navigation, WebSocket, console/window/rejection/XHR/cross-origin/full-load Actions and Steps with source resolution, and posts a malformed browser event to prove the pipeline survives it. The test requires `npm ci`, `npm run build` and Playwright Chromium as described above; it is part of `cargo test --workspace` and CI. Its redirect scenario starts a real CORS server on `127.0.0.1:8789` because Playwright routes do not reliably intercept browser-followed redirects; the redirected fetch/XHR must reach that server without a traceparent header.
