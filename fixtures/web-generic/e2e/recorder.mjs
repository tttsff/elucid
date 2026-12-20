import { createServer } from 'node:http';
import { chromium } from 'playwright';

const previewUrl = process.argv[2];
if (!previewUrl) {
  console.error('usage: node e2e/recorder.mjs <preview-url>');
  process.exit(1);
}

const events = [];
const apiTraceparents = [];
let crossOriginHeaders = null;
let redirectHeaders = [];
let browser;
let redirectServer = null;

function clear() {
  events.length = 0;
  apiTraceparents.length = 0;
  crossOriginHeaders = null;
  redirectHeaders = [];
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

function valuesFor(traceId) {
  return events
    .filter((event) => event.type === 'values' && event.trace_id === traceId)
    .flatMap((event) => (Array.isArray(event.values) ? event.values : []));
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
    } catch {
      // Ignore non-JSON or unrelated requests.
    }
  });
  page.on('response', async (response) => {
    try {
      const url = new URL(response.url());
      if (
        url.pathname.endsWith('/api/customer') &&
        response.request().method() === 'POST'
      ) {
        const payload = await response.json();
        if (payload && typeof payload.traceparent === 'string') {
          apiTraceparents.push(payload.traceparent);
        }
      }
    } catch {
      // Ignore unrelated responses.
    }
  });
  page.on('pageerror', () => {});

  await page.goto(previewUrl, { waitUntil: 'domcontentloaded' });
  await page.waitForSelector('#customer');

  // A huge clickable target must not put an unbounded label or trigger into
  // the evidence stream.
  clear();
  await page.evaluate(() => {
    const button = document.createElement('button');
    button.dataset.testid = 'large-target';
    button.textContent = 'A'.repeat(5000);
    button.style.width = '200px';
    button.style.overflow = 'hidden';
    button.style.whiteSpace = 'nowrap';
    document.body.appendChild(button);
  });
  await page.locator('[data-testid="large-target"]').click();
  const largeAction = await waitFor(
    () =>
      events.find(
        (event) =>
          event.type === 'action_started' &&
          typeof event.label === 'string' &&
          event.label.startsWith('Click "AAAA'),
      ),
    'large target action',
  );
  if (largeAction.label.length > 220 || largeAction.trigger.length > 220) {
    throw new Error(
      `unbounded target metadata: label=${largeAction.label.length} trigger=${largeAction.trigger.length}`,
    );
  }
  await waitFor(
    () =>
      events.some(
        (event) =>
          event.type === 'action_ended' &&
          event.trace_id === largeAction.trace_id,
      ),
    'large target action ended',
  );
  await page.evaluate(() =>
    document.querySelector('[data-testid="large-target"]')?.remove(),
  );

  // An input on a different field must not be attributed to the previous
  // field's Action when no click/focus starts a new Action.
  clear();
  await page.evaluate(() => {
    for (const id of ['First field', 'Second field']) {
      const input = document.createElement('input');
      input.setAttribute('aria-label', id);
      input.dataset.testid = id === 'First field' ? 'first-field' : 'second-field';
      document.body.appendChild(input);
    }
  });
  await page.locator('[data-testid="first-field"]').click();
  await page.locator('[data-testid="first-field"]').fill('one');
  const firstInputAction = await waitFor(
    () =>
      events.find(
        (event) =>
          event.type === 'action_started' &&
          event.label === 'Type into "First field"',
      ),
    'first field input action',
  );
  await page.evaluate(() => {
    const second = document.querySelector('[data-testid="second-field"]');
    second.value = 'two';
    second.dispatchEvent(new Event('input', { bubbles: true }));
  });
  const secondInputAction = await waitFor(
    () =>
      events.find(
        (event) =>
          event.type === 'action_started' &&
          event.label === 'Type into "Second field"',
      ),
    'second field input action',
  );
  if (secondInputAction.trace_id === firstInputAction.trace_id) {
    throw new Error('an input on a new field reused the previous input Action');
  }
  await waitFor(
    () =>
      events.some(
        (event) =>
          event.type === 'action_ended' &&
          event.trace_id === secondInputAction.trace_id,
      ),
    'second field input action ended',
  );

  // A submit-like button click inside an input session must be visible even
  // when it is not inside a form and therefore produces no submit event.
  clear();
  await page.evaluate(() => {
    const field = document.createElement('input');
    field.setAttribute('aria-label', 'Submit field');
    field.dataset.testid = 'submit-field';
    const button = document.createElement('button');
    button.textContent = 'Loose submit';
    button.dataset.testid = 'loose-submit';
    document.body.append(field, button);
  });
  await page.locator('[data-testid="submit-field"]').click();
  await page.locator('[data-testid="submit-field"]').fill('value');
  const submitInputAction = await waitFor(
    () =>
      events.find(
        (event) =>
          event.type === 'action_started' &&
          event.label === 'Type into "Submit field"',
      ),
    'submit-style input action',
  );
  await page.locator('[data-testid="loose-submit"]').click();
  await waitFor(
    () =>
      events.some(
        (event) =>
          event.type === 'step' &&
          event.trace_id === submitInputAction.trace_id &&
          event.kind === 'ui.event' &&
          event.attributes &&
          event.attributes['engine.event'] === 'click',
      ),
    'submit-style click step',
  );
  await waitFor(
    () =>
      events.some(
        (event) =>
          event.type === 'action_ended' &&
          event.trace_id === submitInputAction.trace_id,
      ),
    'submit-style input action ended',
  );
  await page.evaluate(() => {
    for (const selector of [
      '[data-testid="first-field"]',
      '[data-testid="second-field"]',
      '[data-testid="submit-field"]',
      '[data-testid="loose-submit"]',
    ]) {
      document.querySelector(selector)?.remove();
    }
  });

  // Request-object bodies must be captured in values mode (not dropped just
  // because the caller passed a Request instead of an init object).
  clear();
  await page.evaluate(() => {
    const button = document.createElement('button');
    button.dataset.testid = 'request-body-button';
    button.textContent = 'Request body fetch';
    button.addEventListener('click', () => {
      const request = new Request('/api/customer', {
        method: 'POST',
        headers: { 'content-type': 'application/json' },
        body: JSON.stringify({ name: 'request-object' }),
      });
      fetch(request).then((response) => response.text()).catch(() => {});
    });
    document.body.appendChild(button);
  });
  await page.locator('[data-testid="request-body-button"]').click();
  const requestBodyAction = await waitFor(
    () => startedFor('Click "Request body fetch"'),
    'Request-object Action',
  );
  await waitFor(
    () =>
      valuesFor(requestBodyAction.trace_id).some(
        (value) =>
          value.label === 'request body' &&
          String(value.content).includes('request-object'),
      ),
    'Request-object request body value',
  );
  await waitFor(
    () =>
      events.some(
        (event) =>
          event.type === 'action_ended' &&
          event.trace_id === requestBodyAction.trace_id,
      ),
    'Request-object action_ended',
  );

  // A response without Content-Type must default to text capture.
  clear();
  await page.evaluate(() => {
    const button = document.createElement('button');
    button.dataset.testid = 'no-content-type-button';
    button.textContent = 'No content type fetch';
    button.addEventListener('click', () => {
      fetch('/api/no-content-type').then((response) => response.text()).catch(() => {});
    });
    document.body.appendChild(button);
  });
  await page.locator('[data-testid="no-content-type-button"]').click();
  const noContentTypeAction = await waitFor(
    () => startedFor('Click "No content type fetch"'),
    'no-content-type Action',
  );
  await waitFor(
    () =>
      valuesFor(noContentTypeAction.trace_id).some(
        (value) =>
          value.label === 'response body' &&
          String(value.content).includes('plain-without-content-type'),
      ),
    'no-content-type response value',
  );
  await waitFor(
    () =>
      events.some(
        (event) =>
          event.type === 'action_ended' &&
          event.trace_id === noContentTypeAction.trace_id,
      ),
    'no-content-type action_ended',
  );

  // Streaming event-stream responses must not be cloned/buffered for values.
  clear();
  await page.evaluate(() => {
    const button = document.createElement('button');
    button.dataset.testid = 'stream-button';
    button.textContent = 'Stream fetch';
    button.addEventListener('click', () => {
      fetch('/api/stream').then((response) => response.text()).catch(() => {});
    });
    document.body.appendChild(button);
  });
  await page.locator('[data-testid="stream-button"]').click();
  const streamAction = await waitFor(
    () => startedFor('Click "Stream fetch"'),
    'stream Action',
  );
  await waitFor(
    () => stepsFor(streamAction.trace_id).some((step) => step.kind === 'http.client'),
    'stream HTTP step',
  );
  await waitFor(
    () =>
      events.some(
        (event) =>
          event.type === 'action_ended' &&
          event.trace_id === streamAction.trace_id,
      ),
    'stream action_ended',
  );
  for (let attempt = 0; attempt < 20; attempt += 1) {
    if (
      valuesFor(streamAction.trace_id).some(
        (value) => value.label === 'response body',
      )
    ) {
      throw new Error('streaming response body was captured');
    }
    await new Promise((resolve) => setTimeout(resolve, 50));
  }
  await page.evaluate(() => {
    for (const selector of [
      '[data-testid="request-body-button"]',
      '[data-testid="no-content-type-button"]',
      '[data-testid="stream-button"]',
    ]) {
      document.querySelector(selector)?.remove();
    }
  });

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
  await waitFor(
    () => apiTraceparents.length > 0,
    'same-origin fetch traceparent at the backend',
  );
  if (!apiTraceparents.at(-1).startsWith('00-')) {
    throw new Error('same-origin fetch did not reach the backend with traceparent');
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
  await waitFor(
    () => apiTraceparents.length > 0,
    'same-origin XHR traceparent at the backend',
  );
  if (!apiTraceparents.at(-1).startsWith('00-')) {
    throw new Error('same-origin XHR did not reach the backend with traceparent');
  }

  // An XHR opened inside one Action but sent after that Action has ended must
  // be attributed to the Action that sends it, never to the ended Action.
  clear();
  await page.evaluate(() => {
    const open = document.createElement('button');
    open.id = 'split-open';
    open.textContent = 'Split open';
    open.addEventListener('click', () => {
      const xhr = new XMLHttpRequest();
      window.__engineSplitXhr = xhr;
      xhr.open('POST', '/api/customer');
      xhr.setRequestHeader('content-type', 'application/json');
    });
    const send = document.createElement('button');
    send.id = 'split-send';
    send.textContent = 'Split send';
    send.addEventListener('click', () => {
      window.__engineSplitXhr.send(JSON.stringify({ name: 'split-send' }));
    });
    document.body.append(open, send);
  });
  await page.locator('#split-open').click();
  const splitOpen = await waitFor(
    () => startedFor('Click "Split open"'),
    'split open action_started',
  );
  await waitFor(
    () =>
      events.some(
        (event) =>
          event.type === 'action_ended' &&
          event.trace_id === splitOpen.trace_id,
      ),
    'split open action ended before send',
  );
  await page.locator('#split-send').click();
  const splitSend = await waitFor(
    () => startedFor('Click "Split send"'),
    'split send action_started',
  );
  await waitFor(
    () =>
      stepsFor(splitSend.trace_id).some(
        (step) =>
          step.kind === 'http.client' &&
          step.attributes &&
          step.attributes['engine.xhr'] === true,
      ),
    'XHR sent in a later action attributed to that later action',
  );
  if (
    stepsFor(splitOpen.trace_id).some(
      (step) =>
        step.kind === 'http.client' &&
        step.attributes &&
        step.attributes['engine.xhr'] === true,
    )
  ) {
    throw new Error('XHR opened in an ended action was attributed to the ended action');
  }
  await page.evaluate(() => {
    document.querySelector('#split-open')?.remove();
    document.querySelector('#split-send')?.remove();
    window.__engineSplitXhr = null;
  });

  // Reusing an XHR while its first request is still in flight must remove the
  // old completion listener and record the aborted request as an error, not
  // let the aborted request inherit the new request's successful status.
  clear();
  await page.route('**/api/slow-xhr', async (route) => {
    await new Promise((resolve) => setTimeout(resolve, 1200));
    try {
      await route.fulfill({
        status: 200,
        headers: { 'content-type': 'application/json' },
        body: '{"ok":true}',
      });
    } catch {
      // The browser aborted the slow request after the XHR was reused.
    }
  });
  await page.evaluate(() => {
    const a = document.createElement('button');
    a.id = 'xhr-reuse-a';
    a.textContent = 'XHR reuse A';
    a.addEventListener('click', () => {
      const xhr = new XMLHttpRequest();
      window.__engineReuseXhr = xhr;
      xhr.open('GET', '/api/slow-xhr');
      xhr.send();
    });
    const b = document.createElement('button');
    b.id = 'xhr-reuse-b';
    b.textContent = 'XHR reuse B';
    b.addEventListener('click', () => {
      window.__engineReuseXhr.open('POST', '/api/customer');
      window.__engineReuseXhr.setRequestHeader('content-type', 'application/json');
      window.__engineReuseXhr.send(JSON.stringify({ name: 'reuse-b' }));
    });
    document.body.append(a, b);
  });
  await page.locator('#xhr-reuse-a').click();
  const reuseA = await waitFor(
    () => startedFor('Click "XHR reuse A"'),
    'XHR reuse A action_started',
  );
  await new Promise((resolve) => setTimeout(resolve, 50));
  await page.locator('#xhr-reuse-b').click();
  const reuseB = await waitFor(
    () => startedFor('Click "XHR reuse B"'),
    'XHR reuse B action_started',
  );
  await waitFor(
    () =>
      events.some(
        (event) =>
          event.type === 'action_ended' &&
          event.trace_id === reuseB.trace_id,
      ),
    'XHR reuse B action_ended',
  );
  const aborted = await waitFor(
    () =>
      stepsFor(reuseA.trace_id).find(
        (step) =>
          step.kind === 'http.client' &&
          step.attributes &&
          step.attributes['engine.xhr'] === true &&
          String(step.attributes['url.full']).endsWith('/api/slow-xhr'),
      ),
    'aborted XHR step',
  );
  if (
    aborted.status !== 'error' ||
    aborted.attributes['http.response.status_code'] === 200
  ) {
    throw new Error(
      `aborted XHR inherited a successful HTTP status: ${JSON.stringify(aborted)}`,
    );
  }
  const reuseBSteps = stepsFor(reuseB.trace_id).filter(
    (step) =>
      step.kind === 'http.client' &&
      step.attributes &&
      step.attributes['engine.xhr'] === true,
  );
  if (reuseBSteps.length !== 1) {
    throw new Error(
      `reused XHR produced ${reuseBSteps.length} HTTP steps for its sending Action`,
    );
  }
  if (
    reuseBSteps[0].status !== 'ok' ||
    reuseBSteps[0].attributes['http.response.status_code'] !== 200
  ) {
    throw new Error('reused XHR did not record its successful request');
  }
  await page.evaluate(() => {
    document.querySelector('#xhr-reuse-a')?.remove();
    document.querySelector('#xhr-reuse-b')?.remove();
    window.__engineReuseXhr = null;
  });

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

  // A same-origin request that redirects cross-origin must not carry
  // traceparent to the redirect target (fetch and XHR). Playwright routes do
  // not reliably intercept browser-followed redirects, so use a real CORS
  // server on the documented redirect port.
  clear();
  redirectHeaders = [];
  redirectServer = createServer((request, response) => {
    redirectHeaders.push(request.headers);
    const headers = {
      'access-control-allow-origin': '*',
      'access-control-allow-methods': 'GET,POST,OPTIONS',
      'access-control-allow-headers': 'content-type',
      'content-type': 'text/plain',
    };
    if (request.method === 'OPTIONS') {
      response.writeHead(204, headers);
      response.end();
      return;
    }
    response.writeHead(200, headers);
    response.end('ok');
  });
  await new Promise((resolve, reject) => {
    redirectServer.once('error', reject);
    redirectServer.listen(8789, '127.0.0.1', resolve);
  });
  await page.getByRole('button', { name: 'Fetch redirect cross-origin' }).click();
  await waitFor(
    () => redirectHeaders.length > 0,
    'fetch redirect cross-origin',
  );
  if (redirectHeaders.some((headers) => headers.traceparent)) {
    throw new Error('traceparent leaked through a same-origin fetch redirect');
  }
  clear();
  redirectHeaders = [];
  await page
    .getByRole('button', { name: 'XHR redirect cross-origin' })
    .click();
  await waitFor(
    () => redirectHeaders.length > 0,
    'xhr redirect cross-origin',
  );
  if (redirectHeaders.some((headers) => headers.traceparent)) {
    throw new Error('traceparent leaked through a same-origin XHR redirect');
  }
  await new Promise((resolve) => redirectServer.close(resolve));
  redirectServer = null;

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
  if (redirectServer) {
    await new Promise((resolve) => redirectServer.close(resolve));
  }
  await browser?.close();
}
