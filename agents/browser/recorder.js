(() => {
  const config = window.__ENGINE_RECORDER__;
  if (
    !config ||
    typeof config.token !== 'string' ||
    typeof config.events !== 'string' ||
    !config.token ||
    !config.events
  ) {
    return;
  }
  if (
    typeof window.fetch !== 'function' ||
    !window.crypto ||
    typeof window.crypto.getRandomValues !== 'function'
  ) {
    return;
  }

  const IDLE_MS = 700;
  const originalFetch = window.fetch.bind(window);
  const token = config.token;
  const eventsUrl = config.events;
  const sameOrigin = (url) => url.origin === window.location.origin;

  let activeAction = null;
  let eventQueue = Promise.resolve();

  function randomHex(byteLength) {
    const bytes = new Uint8Array(byteLength);
    window.crypto.getRandomValues(bytes);
    return Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
  }

  function nowMs() {
    return Date.now();
  }

  function parseStackFrames(stack) {
    if (typeof stack !== 'string') return [];
    const frames = [];
    for (const rawLine of stack.split('\n')) {
      const line = rawLine.trim();
      if (!line.startsWith('at ')) continue;
      let rest = line.slice(3).trim();
      if (rest.startsWith('async ')) {
        rest = rest.slice(6).trim();
      }
      let fn = null;
      let location = rest;
      const open = rest.lastIndexOf(' (');
      if (open !== -1 && rest.endsWith(')')) {
        fn = rest.slice(0, open).trim() || null;
        location = rest.slice(open + 2, -1).trim();
      }
      const match = /^(.*):(\d+):(\d+)$/.exec(location);
      if (!match) continue;
      const url = match[1];
      const lineNumber = Number(match[2]);
      const column = Number(match[3]);
      if (
        !url ||
        !/^https?:\/\//i.test(url) ||
        !Number.isInteger(lineNumber) ||
        !Number.isInteger(column) ||
        lineNumber < 1 ||
        column < 1
      ) {
        continue;
      }
      frames.push({ function: fn, url, line: lineNumber, column });
    }
    return frames;
  }

  function postEvent(event) {
    let body;
    try {
      body = JSON.stringify(event);
    } catch {
      return;
    }
    eventQueue = eventQueue.then(async () => {
      try {
        await originalFetch(eventsUrl, {
          method: 'POST',
          headers: {
            'content-type': 'application/json',
            'x-engine-token': token,
          },
          body,
        });
      } catch {
        // Event delivery is best-effort and must never affect the app.
      }
    });
  }

  function endAction(action) {
    if (action.ended) return;
    action.ended = true;
    if (action.idleTimer !== null) {
      clearTimeout(action.idleTimer);
      action.idleTimer = null;
    }
    if (activeAction === action) {
      activeAction = null;
    }
    postEvent({
      type: 'action_ended',
      trace_id: action.traceId,
      root_span_id: action.rootSpanId,
      timestamp_ms: nowMs(),
      status: 'completed',
    });
  }

  function scheduleIdleEnd(action) {
    if (action.ended || activeAction !== action) return;
    if (action.idleTimer !== null) {
      clearTimeout(action.idleTimer);
      action.idleTimer = null;
    }
    const elapsed = nowMs() - action.lastActivityAt;
    const delay = Math.max(0, IDLE_MS - elapsed);
    action.idleTimer = setTimeout(() => {
      action.idleTimer = null;
      if (action.ended || activeAction !== action) return;
      if (action.inFlight > 0) return;
      if (nowMs() - action.lastActivityAt < IDLE_MS) {
        scheduleIdleEnd(action);
        return;
      }
      endAction(action);
    }, delay);
  }

  function describeTarget(target) {
    if (!(target instanceof Element)) return null;
    const tag = target.tagName.toLowerCase();
    const text = (target.textContent || '').replace(/\s+/g, ' ').trim();
    const ariaLabel = (target.getAttribute('aria-label') || '').trim();
    const labelText = text || ariaLabel || tag;
    return {
      label: `Click "${labelText}"`,
      trigger: target.id ? `${tag}#${target.id}` : labelText,
    };
  }

  function startAction(targetInfo) {
    const traceId = randomHex(16);
    const rootSpanId = randomHex(8);
    const timestampMs = nowMs();
    const frames = parseStackFrames(new Error().stack);
    const action = {
      traceId,
      rootSpanId,
      label: targetInfo.label,
      trigger: targetInfo.trigger,
      lastActivityAt: timestampMs,
      inFlight: 0,
      idleTimer: null,
      ended: false,
    };
    activeAction = action;
    postEvent({
      type: 'action_started',
      trace_id: traceId,
      root_span_id: rootSpanId,
      label: targetInfo.label,
      trigger: targetInfo.trigger,
      timestamp_ms: timestampMs,
      frames,
    });
    scheduleIdleEnd(action);
  }

  function recordClick(event) {
    try {
      const targetInfo = describeTarget(event.target);
      if (!targetInfo) return;
      if (activeAction) {
        endAction(activeAction);
      }
      startAction(targetInfo);
    } catch {
      // The recorder must never interfere with the application.
    }
  }

  function resolveRequestUrl(input) {
    if (input instanceof Request) {
      return new URL(input.url, window.location.href);
    }
    if (typeof input === 'string' || input instanceof URL) {
      return new URL(String(input), window.location.href);
    }
    if (input && typeof input.url === 'string') {
      return new URL(input.url, window.location.href);
    }
    return null;
  }

  function isEngineRequest(url) {
    return (
      sameOrigin(url) &&
      (url.pathname === '/_engine' || url.pathname.startsWith('/_engine/'))
    );
  }

  function requestMethod(input, init) {
    if (init && typeof init.method === 'string') {
      return init.method.toUpperCase();
    }
    if (input instanceof Request) {
      return input.method.toUpperCase();
    }
    return 'GET';
  }

  function headersFor(input, init) {
    const headers = new Headers(input instanceof Request ? input.headers : undefined);
    if (init && typeof init === 'object' && init.headers !== undefined) {
      new Headers(init.headers).forEach((value, key) => headers.set(key, value));
    }
    return headers;
  }

  function initWithTraceparent(input, init, traceparent) {
    const headers = headersFor(input, init);
    headers.set('traceparent', traceparent);
    const base = init && typeof init === 'object' ? init : {};
    return { ...base, headers };
  }

  function postFetchStep(
    action,
    clientSpanId,
    method,
    url,
    startedAtMs,
    response,
    error,
    frames,
  ) {
    const endedAtMs = nowMs();
    const attributes = {
      'http.request.method': method,
      'url.full': url.href,
    };
    if (response) {
      attributes['http.response.status_code'] = response.status;
    } else if (error) {
      attributes['error.type'] = error instanceof Error ? error.name : 'Error';
    }
    const errorMessage = error
      ? error instanceof Error
        ? error.message
        : String(error)
      : null;
    postEvent({
      type: 'step',
      trace_id: action.traceId,
      span_id: clientSpanId,
      parent_span_id: action.rootSpanId,
      kind: 'http.client',
      name: `${method} ${url.pathname}${url.search}`,
      started_at_ms: startedAtMs,
      duration_ms: Math.max(0, endedAtMs - startedAtMs),
      status: response ? 'ok' : 'error',
      error: errorMessage,
      attributes,
      frames,
    });
  }

  function finishFetch(
    action,
    clientSpanId,
    method,
    url,
    startedAtMs,
    response,
    error,
    frames,
  ) {
    action.inFlight = Math.max(0, action.inFlight - 1);
    action.lastActivityAt = nowMs();
    try {
      postFetchStep(
        action,
        clientSpanId,
        method,
        url,
        startedAtMs,
        response,
        error,
        frames,
      );
    } catch {
      // Recording a step must not affect the caller's fetch.
    }
    scheduleIdleEnd(action);
  }

  window.fetch = function engineFetch(input, init) {
    const action = activeAction;
    if (!action) {
      return originalFetch(input, init);
    }

    let url;
    let method;
    let frames;
    let clientSpanId;
    try {
      url = resolveRequestUrl(input);
      if (!url || isEngineRequest(url)) {
        return originalFetch(input, init);
      }
      method = requestMethod(input, init);
      frames = parseStackFrames(new Error().stack);
      clientSpanId = randomHex(8);
    } catch {
      return originalFetch(input, init);
    }

    const startedAtMs = nowMs();
    action.inFlight += 1;
    action.lastActivityAt = startedAtMs;

    let nextInit = init;
    if (sameOrigin(url)) {
      const traceparent = `00-${action.traceId}-${clientSpanId}-01`;
      try {
        nextInit = initWithTraceparent(input, init, traceparent);
      } catch {
        nextInit = init;
      }
    }

    let result;
    try {
      result = originalFetch(input, nextInit);
    } catch (error) {
      finishFetch(
        action,
        clientSpanId,
        method,
        url,
        startedAtMs,
        null,
        error,
        frames,
      );
      throw error;
    }

    result
      .then(
        (response) => {
          finishFetch(
            action,
            clientSpanId,
            method,
            url,
            startedAtMs,
            response,
            null,
            frames,
          );
        },
        (error) => {
          finishFetch(
            action,
            clientSpanId,
            method,
            url,
            startedAtMs,
            null,
            error,
            frames,
          );
        },
      )
      .catch(() => {});
    return result;
  };

  document.addEventListener('click', recordClick, true);
})();
