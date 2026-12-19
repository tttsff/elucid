import { chromium } from 'playwright';

const previewUrl = process.argv[2];
if (!previewUrl) {
  console.error('usage: node e2e/recorder.mjs <preview-url>');
  process.exit(1);
}

const events = [];
const apiRequests = [];
let crossOriginHeaders = null;
let browser;

function clear() {
  events.length = 0;
  apiRequests.length = 0;
  crossOriginHeaders = null;
}

function waitFor(predicate, description, timeout = 12_000) {
  return new Promise((resolve, reject) => {
    const deadline = Date.now() + timeout;
    const tick = () => {
      try {
        const value = predicate();
        if (value) {
          resolve(value);
          return;
        }
      } catch (error) {
        reject(error);
        return;
      }
      if (Date.now() >= deadline) {
        reject(new Error(`timed out waiting for ${description}`));
        return;
      }
      setTimeout(tick, 50);
    };
    tick();
  });
}

function startedFor(label) {
  return events.find((event) => event.type === 'action_started' && event.label === label);
}

function stepsFor(traceId) {
  return events.filter((event) => event.type === 'step' && event.trace_id === traceId);
}

async function main() {
  browser = await chromium.launch();
  const page = await browser.newPage();
  page.on('request', (request) => {
    try {
      const url = new URL(request.url());
      if (
        url.pathname === '/_engine/events' &&
        request.method() === 'POST'
      ) {
        const payload = request.postData();
        if (payload) {
          const event = JSON.parse(payload);
          if (event && typeof event.type === 'string') events.push(event);
        }
      }
      if (
        url.origin === new URL(previewUrl).origin &&
        url.pathname === '/api/customer' &&
        request.method() === 'POST'
      ) {
        apiRequests.push({ headers: request.headers() });
      }
    } catch {
      // Ignore non-JSON or unrelated requests.
    }
  });
  page.on('pageerror', () => {});

  await page.goto(previewUrl, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#customer');

  // Input sessions: one grouped Action label, focus/input/change/submit steps,
  // and a same-origin fetch carrying traceparent.
  clear();
  await page.getByLabel('Customer name').click();
  await page.getByLabel('Customer name').fill('Ada');
  await page.getByRole('button', { name: 'Save customer' }).click();
  const inputAction = await waitFor(
    () => startedFor('Type into "Customer name"'),
    'input action_started',
  );
  await waitFor(
    () =>
      events.some(
        (event) =>
          event.type === 'action_ended' &&
          event.trace_id === inputAction.trace_id,
      ),
    'input action_ended',
  );
  const inputSteps = stepsFor(inputAction.trace_id);
  const inputEvents = inputSteps
    .map((step) => step.attributes && step.attributes['engine.event'])
    .filter(Boolean);
  for (const expected of ['focus', 'input', 'change', 'submit']) {
    if (!inputEvents.includes(expected)) {
      throw new Error(`input session is missing ${expected} step: ${JSON.stringify(inputEvents)}`);
    }
  }
  if (
    !inputSteps.some(
      (step) =>
        step.kind === 'http.client' &&
        step.attributes &&
        step.attributes['http.request.method'] === 'POST' &&
        String(step.attributes['url.full']).endsWith('/api/customer'),
    )
  ) {
    throw new Error(`input session is missing its HTTP step: ${JSON.stringify(inputSteps)}`);
  }
  if (events.some((event) => event.type === 'action_started' && event.label === 'Click "Save customer"')) {
    throw new Error('the submit click started a second Action');
  }
  const sameOrigin = apiRequests.at(-1);
  if (!sameOrigin || !sameOrigin.headers.traceparent) {
    throw new Error('same-origin fetch did not carry traceparent');
  }

  // SPA history navigation belongs to the click Action and does not start a
  // second Action.
  clear();
  await page.getByRole('button', { name: 'Open details' }).click();
  const navigationAction = await waitFor(
    () => startedFor('Click "Open details"'),
    'navigation action_started',
  );
  await waitFor(
    () =>
      events.some(
        (event) =>
          event.type === 'step' &&
          event.trace_id === navigationAction.trace_id &&
          event.kind === 'navigation',
      ),
    'navigation step',
  );
  await waitFor(
    () =>
      events.some(
        (event) =>
          event.type === 'action_ended' &&
          event.trace_id === navigationAction.trace_id,
      ),
    'navigation action_ended',
  );
  if (
    events.filter((event) => event.type === 'action_started').length !== 1
  ) {
    throw new Error('pushState started a second Action');
  }

  // WebSocket open/message/close become steps.
  clear();
  await page.getByRole('button', { name: 'Echo WebSocket' }).click();
  const socketAction = await waitFor(
    () => startedFor('Click "Echo WebSocket"'),
    'websocket action_started',
  );
  await waitFor(
    () => {
      const kinds = stepsFor(socketAction.trace_id).map((step) => step.kind);
      return kinds.includes('web_socket');
    },
    'websocket step',
  );
  await waitFor(
    () => {
      const steps = stepsFor(socketAction.trace_id);
      const open = steps.some(
        (step) =>
          step.kind === 'web_socket' &&
          step.attributes &&
          step.attributes['engine.event'] === 'open',
      );
      const message = steps.some(
        (step) =>
          step.kind === 'web_socket' &&
          step.attributes &&
          step.attributes['engine.event'] === 'message',
      );
      const close = steps.some(
        (step) =>
          step.kind === 'web_socket' &&
          step.attributes &&
          step.attributes['engine.event'] === 'close',
      );
      return open && message && close;
    },
    'websocket open/message/close',
  );

  // console.error becomes an error-status console step.
  clear();
  await page.getByRole('button', { name: 'Console error' }).click();
  const consoleAction = await waitFor(
    () => startedFor('Click "Console error"'),
    'console action_started',
  );
  await waitFor(
    () =>
      stepsFor(consoleAction.trace_id).some(
        (step) => step.kind === 'console' && step.status === 'error',
      ),
    'console error step',
  );

  // A thrown window error and an unhandled rejection are separate error steps.
  clear();
  await page.getByRole('button', { name: 'Throw JS error' }).click();
  await waitFor(
    () =>
      events.some(
        (event) =>
          event.type === 'step' &&
          event.kind === 'error' &&
          event.attributes &&
          event.attributes['engine.event'] === 'window.error',
      ),
    'window error step',
  );

  clear();
  await page.getByRole('button', { name: 'Reject promise' }).click();
  await waitFor(
    () =>
      events.some(
        (event) =>
          event.type === 'step' &&
          event.kind === 'error' &&
          event.attributes &&
          event.attributes['engine.event'] === 'unhandledrejection',
      ),
    'unhandled rejection step',
  );

  // XHR metadata and traceparent are recorded same-origin.
  clear();
  await page.getByRole('button', { name: 'XHR customer' }).click();
  const xhrAction = await waitFor(
    () => startedFor('Click "XHR customer"'),
    'xhr action_started',
  );
  await waitFor(
    () =>
      stepsFor(xhrAction.trace_id).some(
        (step) =>
          step.kind === 'http.client' &&
          step.attributes &&
          step.attributes['engine.xhr'] === true,
      ),
    'xhr http step',
  );
  await waitFor(() => apiRequests.length > 0, 'xhr request');
  if (!apiRequests.at(-1).headers.traceparent) {
    throw new Error('same-origin XHR did not carry traceparent');
  }

  // Cross-origin fetches never receive traceparent.
  clear();
  await page.route('http://127.0.0.1:9/**', async (route) => {
    crossOriginHeaders = route.request().headers();
    await route.fulfill({
      status: 200,
      headers: { 'access-control-allow-origin': '*' },
      body: 'ok',
    });
  });
  await page.getByRole('button', { name: 'Fetch cross-origin' }).click();
  await waitFor(() => crossOriginHeaders !== null, 'cross-origin request');
  if (crossOriginHeaders && crossOriginHeaders.traceparent) {
    throw new Error('traceparent leaked to a cross-origin request');
  }
  await page.unroute('http://127.0.0.1:9/**');

  // pagehide ends the active Action and flushes action_ended with keepalive.
  clear();
  await page.getByRole('button', { name: 'Leave page' }).click();
  await waitFor(
    () =>
      events.some(
        (event) =>
          event.type === 'action_ended' &&
          event.trace_id &&
          events.some(
            (started) =>
              started.type === 'action_started' &&
              started.label === 'Click "Leave page"' &&
              started.trace_id === event.trace_id,
          ),
      ),
    'pagehide action_ended',
  );
  await page.waitForURL('**/left');
  await page.waitForSelector('#customer');
  const loadAction = await waitFor(
    () =>
      events.find(
        (event) =>
          event.type === 'action_started' && event.label === 'Load "/left"',
      ),
    'full-load action',
  );
  await waitFor(
    () =>
      events.some(
        (event) =>
          event.type === 'action_ended' &&
          event.trace_id === loadAction.trace_id,
      ),
    'full-load action_ended',
  );

  console.log('ok');
}

try {
  await main();
} catch (error) {
  console.error(error);
  process.exitCode = 1;
} finally {
  await browser?.close();
}
