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
  if (window.__ENGINE_RECORDER_INSTALLED__) {
    return;
  }
  window.__ENGINE_RECORDER_INSTALLED__ = true;

  const IDLE_MS = 700;
  const originalFetch = window.fetch.bind(window);
  const originalConsoleError =
    typeof console.error === 'function'
      ? console.error.bind(console)
      : function () {};
  const token = config.token;
  const eventsUrl = config.events;
  const configUrl = typeof config.config === 'string' ? config.config : '/_engine/config';
  let valuesMode = config.values === true;
  const sameOrigin = (url) => url.origin === window.location.origin;
  const MAX_STEP_NAME = 240;
  const MAX_VALUE_CHARS = 8192;
  const MAX_TARGET_LABEL = 160;
  const MAX_LOCATOR_TEXT = 100;
  const MAX_LOCATOR_SCAN = 3000;
  const MAX_PAGE_URL = 2048;

  let activeAction = null;
  let inputSession = null;
  const pendingBodies = [];
  let flushScheduled = false;
  const pageId = randomHex(8);
  const formNumbers = new WeakMap();
  let formCount = 0;
  let uiSequence = 0;

  function randomHex(byteLength) {
    const bytes = new Uint8Array(byteLength);
    window.crypto.getRandomValues(bytes);
    return Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('');
  }

  function nowMs() {
    return Date.now();
  }

  function truncate(value, limit) {
    if (typeof value !== 'string') return '';
    return value.length > limit ? `${value.slice(0, limit)}…` : value;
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

  function captureFrames() {
    try {
      return parseStackFrames(new Error().stack);
    } catch {
      return [];
    }
  }

  function flushPending() {
    flushScheduled = false;
    const batch = pendingBodies.splice(0, pendingBodies.length);
    for (const body of batch) {
      try {
        originalFetch(eventsUrl, {
          method: 'POST',
          headers: {
            'content-type': 'application/json',
            'x-engine-token': token,
          },
          body,
          keepalive: true,
        }).catch(() => {});
      } catch {
        // Event delivery is best-effort and must never affect the app.
      }
    }
  }

  function scheduleFlush() {
    if (flushScheduled) return;
    flushScheduled = true;
    try {
      setTimeout(flushPending, 0);
    } catch {
      flushPending();
    }
  }

  async function refreshValuesMode() {
    try {
      const response = await originalFetch(configUrl, {
        headers: { 'x-engine-token': token },
        cache: 'no-store',
      });
      if (!response.ok) return;
      const data = await response.json();
      if (typeof data.valuesMode === 'boolean') valuesMode = data.valuesMode;
    } catch {
      // Values mode polling is best-effort.
    }
  }

  function isTextMediaType(mediaType) {
    if (typeof mediaType !== 'string' || mediaType.trim() === '') return true;
    const lower = mediaType.toLowerCase();
    return (
      lower.startsWith('text/') ||
      lower.includes('json') ||
      lower.includes('xml') ||
      lower.includes('x-www-form-urlencoded') ||
      lower.includes('javascript')
    );
  }

  function isStreamingMediaType(mediaType) {
    return (
      typeof mediaType === 'string' &&
      mediaType.toLowerCase().startsWith('text/event-stream')
    );
  }

  function headerValue(headers, name) {
    try {
      return new Headers(headers ?? []).get(name);
    } catch {
      return null;
    }
  }

  function captureTextValue(label, mediaType, text) {
    const truncated = text.length > MAX_VALUE_CHARS;
    const content = truncated ? text.slice(0, MAX_VALUE_CHARS) : text;
    const size = new TextEncoder().encode(content).length;
    return {
      label,
      mediaType,
      content,
      size,
      truncated,
      binary: false,
    };
  }

  function captureBinaryValue(label, mediaType, size) {
    return {
      label,
      mediaType,
      size: Number.isFinite(size) ? Math.max(0, Math.floor(size)) : 0,
      truncated: false,
      binary: true,
    };
  }

  function requestValueFromBody(body, mediaType, label) {
    if (body === undefined || body === null) return [];
    if (typeof body === 'string') return [captureTextValue(label, mediaType, body)];
    if (body instanceof URLSearchParams) {
      return [
        captureTextValue(
          label,
          mediaType ?? 'application/x-www-form-urlencoded',
          body.toString(),
        ),
      ];
    }
    if (typeof FormData !== 'undefined' && body instanceof FormData) {
      const parts = [];
      let binary = null;
      for (const [key, value] of body.entries()) {
        if (typeof value === 'string') {
          parts.push(`${encodeURIComponent(key)}=${encodeURIComponent(value)}`);
        } else if (value && typeof value === 'object' && typeof value.size === 'number') {
          binary = captureBinaryValue(label, value.type || mediaType, value.size);
        }
      }
      const values = [];
      if (parts.length > 0) {
        values.push(
          captureTextValue(label, 'application/x-www-form-urlencoded', parts.join('&')),
        );
      }
      if (binary) values.push(binary);
      return values;
    }
    if (typeof Blob !== 'undefined' && body instanceof Blob) {
      return [captureBinaryValue(label, body.type || mediaType, body.size)];
    }
    if (body instanceof ArrayBuffer) {
      return [captureBinaryValue(label, mediaType, body.byteLength)];
    }
    if (ArrayBuffer.isView(body)) {
      return [captureBinaryValue(label, mediaType, body.byteLength)];
    }
    return [];
  }

  function valuesFromRequestBody(input, mediaType) {
    try {
      const clone = input.clone();
      if (isTextMediaType(mediaType)) {
        return clone.text().then((text) =>
          text ? [captureTextValue('request body', mediaType, text)] : [],
        );
      }
      return clone
        .arrayBuffer()
        .then((buffer) => [captureBinaryValue('request body', mediaType, buffer.byteLength)]);
    } catch {
      return Promise.resolve([]);
    }
  }

  function fetchRequestValues(input, init) {
    const mediaType =
      headerValue(init && init.headers, 'content-type') ||
      (input instanceof Request ? input.headers.get('content-type') : null);
    if (init && init.body !== undefined) {
      return Promise.resolve(
        requestValueFromBody(init.body, mediaType, 'request body'),
      );
    }
    if (input instanceof Request) {
      return valuesFromRequestBody(input, mediaType);
    }
    return Promise.resolve([]);
  }

  function adapterUiAttributes(target) {
    const attributes = {};
    for (const adapter of window.__ENGINE_RECORDER_ADAPTERS__ || []) {
      try {
        const values = adapter.uiStep(target);
        if (!values || typeof values !== 'object') continue;
        for (const [key, value] of Object.entries(values)) {
          if (
            typeof value === 'string' ||
            typeof value === 'number' ||
            typeof value === 'boolean'
          ) {
            attributes[key] = value;
          }
        }
      } catch {
        // An adapter mapping must never affect the application.
      }
    }
    return attributes;
  }

  function postValuesEvent(action, spanId, values) {
    if (!valuesMode || values.length === 0) return;
    postEvent({
      type: 'values',
      trace_id: action.traceId,
      span_id: spanId,
      values,
    });
  }

  async function recordFetchValues(action, spanId, requestValues, response) {
    if (!valuesMode) return;
    let responseValuePromise = Promise.resolve(null);
    if (response) {
      try {
        const mediaType = response.headers.get('content-type');
        const skipResponseBody =
          response.type === 'opaque' ||
          response.bodyUsed ||
          isStreamingMediaType(mediaType);
        if (!skipResponseBody && isTextMediaType(mediaType)) {
          responseValuePromise = response
            .clone()
            .text()
            .then((text) => captureTextValue('response body', mediaType, text))
            .catch(() => null);
        } else if (!skipResponseBody && mediaType) {
          responseValuePromise = Promise.resolve(
            captureBinaryValue(
              'response body',
              mediaType,
              Number(response.headers.get('content-length')),
            ),
          );
        }
      } catch {
        // Body capture must never affect the app.
      }
    }
    let resolvedRequestValues = [];
    try {
      resolvedRequestValues = await Promise.resolve(requestValues);
    } catch {
      resolvedRequestValues = [];
    }
    const values = Array.isArray(resolvedRequestValues)
      ? [...resolvedRequestValues]
      : [];
    const responseValue = await responseValuePromise.catch(() => null);
    if (responseValue) values.push(responseValue);
    postValuesEvent(action, spanId, values);
  }

  void refreshValuesMode();
  const valuesPoll = setInterval(() => {
    void refreshValuesMode();
  }, 1000);
  window.addEventListener(
    'pagehide',
    () => {
      clearInterval(valuesPoll);
    },
    { once: true },
  );

  function postEvent(event) {
    let body;
    try {
      body = JSON.stringify(event);
    } catch {
      return;
    }
    pendingBodies.push(body);
    scheduleFlush();
  }

  function endAction(action) {
    if (!action || action.ended) return;
    action.ended = true;
    if (action.idleTimer !== null) {
      clearTimeout(action.idleTimer);
      action.idleTimer = null;
    }
    if (activeAction === action) {
      activeAction = null;
    }
    if (inputSession && inputSession.action === action) {
      inputSession = null;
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

  function touch(action) {
    if (!action || action.ended) return;
    action.lastActivityAt = nowMs();
    if (activeAction === action) {
      scheduleIdleEnd(action);
    }
  }

  function interactiveControl(target) {
    if (!(target instanceof Element)) return target;
    return (
      target.closest(
        'button, a, summary, [role="button"], [role="link"], input[type="submit"], input[type="button"], input[type="reset"], label',
      ) || target
    );
  }

  function accessibleText(element) {
    let text = '';
    for (const child of element.childNodes) {
      if (child.nodeType === Node.TEXT_NODE) {
        text += child.textContent || '';
      } else if (child.nodeType === Node.ELEMENT_NODE) {
        // Decorative arrows and icons must not become part of click labels.
        if (child.getAttribute('aria-hidden') === 'true') continue;
        text += accessibleText(child);
      }
    }
    return text;
  }

  function describeTarget(target) {
    if (!(target instanceof Element)) return null;
    const control = interactiveControl(target);
    const tag = control.tagName.toLowerCase();
    const text = truncate(
      accessibleText(control).replace(/\s+/g, ' ').trim(),
      MAX_TARGET_LABEL,
    );
    const ariaLabel = truncate(
      (control.getAttribute('aria-label') || '').trim(),
      MAX_TARGET_LABEL,
    );
    const labelText = text || ariaLabel || tag;
    return {
      label: `Click "${labelText}"`,
      trigger: control.id
        ? truncate(`${tag}#${control.id}`, MAX_TARGET_LABEL)
        : labelText,
    };
  }

  function fieldLabel(target) {
    const tag = target.tagName.toLowerCase();
    try {
      if (target.labels && target.labels.length > 0) {
        const label = truncate(
          (target.labels[0].textContent || '').replace(/\s+/g, ' ').trim(),
          MAX_TARGET_LABEL,
        );
        if (label) return label;
      }
    } catch {
      // Ignore label association failures.
    }
    return truncate(
      (target.getAttribute('aria-label') || '').trim() ||
        (target.getAttribute('placeholder') || '').trim() ||
        (target.getAttribute('name') || '').trim() ||
        target.id ||
        tag,
      MAX_TARGET_LABEL,
    );
  }

  // Element selection for replay. Labels above are written for people; the
  // descriptors below let a generated test find the same element again. They
  // describe the control only and never contain a field's value.
  const TEST_ID_ATTRIBUTES = [
    'data-testid',
    'data-test-id',
    'data-test',
    'data-cy',
    'data-qa',
  ];
  const CONTROL_SELECTOR = [
    'button',
    'a[href]',
    'summary',
    'label',
    'input',
    'select',
    'textarea',
    '[contenteditable=""]',
    '[contenteditable="true"]',
    ...[
      'button',
      'link',
      'tab',
      'menuitem',
      'menuitemcheckbox',
      'menuitemradio',
      'option',
      'checkbox',
      'radio',
      'switch',
      'treeitem',
      'combobox',
    ].map((role) => `[role="${role}"]`),
  ].join(', ');
  const NATIVE_ROLE_SELECTORS = {
    button:
      'button, input[type="button"], input[type="submit"], input[type="reset"], input[type="image"]',
    link: 'a[href]',
    checkbox: 'input[type="checkbox"]',
    radio: 'input[type="radio"]',
    combobox: 'select',
    listbox: 'select',
    textbox: 'input, textarea',
    searchbox: 'input[type="search"]',
    spinbutton: 'input[type="number"]',
  };
  const ROLES_NAMED_BY_CONTENT = new Set([
    'button',
    'link',
    'tab',
    'menuitem',
    'menuitemcheckbox',
    'menuitemradio',
    'option',
    'checkbox',
    'radio',
    'switch',
    'treeitem',
  ]);

  function collapse(text) {
    return String(text || '').replace(/\s+/g, ' ').trim();
  }

  function inputType(element) {
    return (element.getAttribute('type') || 'text').toLowerCase();
  }

  function isHidden(element) {
    if (element.closest('[aria-hidden="true"], [hidden]')) return true;
    return (
      typeof element.checkVisibility === 'function' &&
      !element.checkVisibility({ visibilityProperty: true })
    );
  }

  function roleOf(element) {
    const explicit = (element.getAttribute('role') || '').trim().split(/\s+/)[0];
    if (explicit) return explicit;
    const tag = element.tagName.toLowerCase();
    if (tag === 'button') return 'button';
    if (tag === 'a') return element.hasAttribute('href') ? 'link' : null;
    if (tag === 'textarea') return 'textbox';
    if (tag === 'select') return element.multiple || element.size > 1 ? 'listbox' : 'combobox';
    if (tag !== 'input') return null;
    const type = inputType(element);
    if (['button', 'submit', 'reset', 'image'].includes(type)) return 'button';
    if (type === 'checkbox' || type === 'radio') return type;
    if (type === 'number') return 'spinbutton';
    if (element.hasAttribute('list')) return 'combobox';
    if (type === 'search') return 'searchbox';
    return ['text', 'email', 'tel', 'url'].includes(type) ? 'textbox' : null;
  }

  function contentText(element) {
    let text = '';
    for (const child of element.childNodes) {
      if (child.nodeType === Node.TEXT_NODE) {
        text += child.textContent || '';
        continue;
      }
      if (child.nodeType !== Node.ELEMENT_NODE) continue;
      // Nested fields hold user data; hidden nodes are not part of the name.
      if (child.matches('input, select, textarea, script, style') || isHidden(child)) continue;
      const inner =
        child.getAttribute('aria-label') ||
        (child.tagName.toLowerCase() === 'img'
          ? child.getAttribute('alt') || ''
          : contentText(child));
      const inline = window.getComputedStyle(child).display === 'inline';
      text += inline && child.tagName !== 'BR' ? inner : ` ${inner} `;
    }
    return text;
  }

  function accessibleName(element, role) {
    const referenced = (element.getAttribute('aria-labelledby') || '')
      .split(/\s+/)
      .map((id) => (id ? document.getElementById(id) : null))
      .filter(Boolean)
      .map((node) => contentText(node))
      .join(' ');
    if (collapse(referenced)) return collapse(referenced);
    const ariaLabel = collapse(element.getAttribute('aria-label'));
    if (ariaLabel) return ariaLabel;
    if (element.tagName.toLowerCase() === 'input' && role === 'button') {
      const caption = collapse(element.getAttribute('value') || element.getAttribute('alt'));
      if (caption) return caption;
      const type = inputType(element);
      return type === 'submit' ? 'Submit' : type === 'reset' ? 'Reset' : '';
    }
    const labels = labelText(element);
    if (labels) return labels;
    if (ROLES_NAMED_BY_CONTENT.has(role)) {
      const content = collapse(contentText(element));
      if (content) return content;
    }
    return collapse(element.getAttribute('title') || element.getAttribute('placeholder'));
  }

  function labelText(element) {
    return element.labels
      ? collapse(Array.from(element.labels, (label) => contentText(label)).join(' '))
      : '';
  }

  function shortened(text) {
    if (text.length <= MAX_LOCATOR_TEXT) return text;
    const cut = text.slice(0, MAX_LOCATOR_TEXT);
    const space = cut.lastIndexOf(' ');
    return space > 20 ? cut.slice(0, space) : cut;
  }

  // Playwright matches text case-insensitively and as a substring unless asked
  // for an exact match, so count candidates the same way.
  function textMatch(element, candidates, textOf, fullText) {
    const text = shortened(fullText);
    if (candidates.length > MAX_LOCATOR_SCAN) return { text, exact: false, count: null, index: 0 };
    const needle = text.toLowerCase();
    const loose = [];
    for (const candidate of candidates) {
      const value = textOf(candidate);
      if (value.toLowerCase().includes(needle)) loose.push({ candidate, value });
    }
    let matches = loose;
    let exact = false;
    if (loose.length > 1 && text === fullText) {
      const strict = loose.filter((entry) => entry.value === text);
      if (strict.length > 0 && strict.length < loose.length) {
        matches = strict;
        exact = true;
      }
    }
    return {
      text,
      exact,
      count: matches.length,
      index: Math.max(0, matches.findIndex((entry) => entry.candidate === element)),
    };
  }

  function cssMatch(element, value) {
    const matches = Array.from(document.querySelectorAll(value));
    return {
      by: 'css',
      value,
      count: matches.length,
      index: Math.max(0, matches.indexOf(element)),
    };
  }

  function attributeSelector(name, value) {
    return `[${name}="${value.replace(/["\\]/g, '\\$&')}"]`;
  }

  // Ids made by component libraries change between builds or renders.
  function stableId(element) {
    const id = element.id;
    return /^[A-Za-z][\w-]*$/.test(id) &&
      id.length <= 60 &&
      !/\d{2,}|^_?r_|^(radix|headlessui|react-|mui|ember|downshift)/i.test(id)
      ? id
      : null;
  }

  function cssPath(element) {
    const parts = [];
    for (let node = element; node && node !== document.body && parts.length < 8; ) {
      const id = stableId(node);
      if (id) {
        parts.unshift(`#${id}`);
        return parts.join(' > ');
      }
      const tag = node.tagName.toLowerCase();
      const siblings = node.parentElement
        ? Array.from(node.parentElement.children).filter(
            (sibling) => sibling.tagName === node.tagName,
          )
        : [node];
      parts.unshift(siblings.length > 1 ? `${tag}:nth-of-type(${siblings.indexOf(node) + 1})` : tag);
      node = node.parentElement;
    }
    return parts.join(' > ');
  }

  function textLocator(element) {
    const fullText = collapse(contentText(element));
    if (!fullText || !document.body) return null;
    const text = shortened(fullText).toLowerCase();
    const all = Array.from(document.body.querySelectorAll('*'));
    if (all.length > MAX_LOCATOR_SCAN) return { by: 'text', text: shortened(fullText), exact: false, count: null, index: 0 };
    const textOf = (node) => collapse(node.textContent);
    // getByText resolves to the innermost element that contains the text.
    const innermost = all.filter(
      (node) =>
        !node.matches('script, style') &&
        textOf(node).toLowerCase().includes(text) &&
        !Array.from(node.children).some((child) => textOf(child).toLowerCase().includes(text)),
    );
    const own = innermost.find((node) => element.contains(node)) || element;
    return { by: 'text', ...textMatch(own, innermost, textOf, fullText) };
  }

  function locatorsFor(element, isField) {
    const locators = [];
    const unique = () => locators.some((locator) => locator.count === 1);
    for (const attribute of TEST_ID_ATTRIBUTES) {
      const value = element.getAttribute(attribute);
      if (!value || value.length > MAX_LOCATOR_TEXT) continue;
      const match = cssMatch(element, attributeSelector(attribute, value));
      locators.push({ ...match, by: 'testid', attribute, value });
      break;
    }
    const role = roleOf(element);
    const name = role ? accessibleName(element, role) : '';
    if (role && name) {
      const selector = [`[role="${role}"]`, NATIVE_ROLE_SELECTORS[role]].filter(Boolean).join(', ');
      const candidates = Array.from(document.querySelectorAll(selector)).filter(
        (candidate) => roleOf(candidate) === role && !isHidden(candidate),
      );
      const match = textMatch(
        element,
        candidates,
        (candidate) => accessibleName(candidate, role),
        name,
      );
      locators.push({ by: 'role', role, ...match });
    }
    if (isField) {
      const label = labelText(element) || collapse(element.getAttribute('aria-label'));
      if (label) {
        const candidates = Array.from(
          document.querySelectorAll('input, select, textarea, [aria-label]'),
        );
        const labelOf = (field) =>
          labelText(field) || collapse(field.getAttribute('aria-label'));
        locators.push({ by: 'label', ...textMatch(element, candidates, labelOf, label) });
      }
      const placeholder = collapse(element.getAttribute('placeholder'));
      if (placeholder) {
        const candidates = Array.from(document.querySelectorAll('[placeholder]'));
        const placeholderOf = (field) => collapse(field.getAttribute('placeholder'));
        locators.push({
          by: 'placeholder',
          ...textMatch(element, candidates, placeholderOf, placeholder),
        });
      }
    }
    const id = stableId(element);
    if (id) locators.push(cssMatch(element, `#${id}`));
    if (!isField && !unique()) {
      const text = textLocator(element);
      if (text) locators.push(text);
    }
    const fieldName = element.getAttribute('name');
    if (isField && fieldName && fieldName.length <= MAX_LOCATOR_TEXT) {
      locators.push(
        cssMatch(element, `${element.tagName.toLowerCase()}${attributeSelector('name', fieldName)}`),
      );
    }
    if (!unique()) locators.push(cssMatch(element, cssPath(element)));
    return locators;
  }

  function controlKind(element) {
    const tag = element.tagName.toLowerCase();
    if (tag === 'select') return 'select';
    if (tag === 'textarea' || element.isContentEditable) return 'text';
    if (tag === 'label') return element.control ? 'label' : 'click';
    if (tag !== 'input') return 'click';
    const type = inputType(element);
    if (['button', 'submit', 'reset', 'image'].includes(type)) return 'click';
    return ['checkbox', 'radio', 'file'].includes(type) ? type : 'text';
  }

  function isConfidentialField(element) {
    if (element.tagName.toLowerCase() === 'input' && inputType(element) === 'password') return true;
    return /password|one-time-code|^cc-| cc-/i.test(element.getAttribute('autocomplete') || '');
  }

  function formNumber(element) {
    const form = element.form || element.closest('form');
    if (!form) return null;
    if (!formNumbers.has(form)) {
      formCount += 1;
      formNumbers.set(form, formCount);
    }
    return formNumbers.get(form);
  }

  function elementAttributes(target) {
    try {
      if (!(target instanceof Element)) return {};
      const element = target.closest(CONTROL_SELECTOR) || target;
      const control = controlKind(element);
      let located = element;
      if (control === 'checkbox' || control === 'radio') {
        // Styled toggles hide the native input; people click its label.
        const box = element.getBoundingClientRect();
        const hidden =
          typeof element.checkVisibility === 'function' &&
          (isHidden(element) || box.width <= 1 || box.height <= 1);
        if (hidden && element.labels && element.labels.length > 0) located = element.labels[0];
      }
      const descriptor = {
        tag: element.tagName.toLowerCase(),
        control,
        locators: locatorsFor(located, control !== 'click' && control !== 'label' && located === element),
      };
      if (descriptor.tag === 'input') descriptor.type = inputType(element);
      const form = formNumber(element);
      if (form !== null) descriptor.form = form;
      if (isConfidentialField(element)) descriptor.confidential = true;
      return { 'ui.element': descriptor };
    } catch {
      // A missing descriptor only makes a generated test less precise.
      return {};
    }
  }

  function pageAttributes() {
    uiSequence += 1;
    const attributes = { 'page.id': pageId, 'ui.sequence': uiSequence };
    try {
      const url = new URL(window.location.href);
      // Keep client-side routes, drop other fragments: they can carry tokens.
      if (!/^#!?\//.test(url.hash)) url.hash = '';
      if (url.href.length > MAX_PAGE_URL) url.search = '';
      if (url.href.length <= MAX_PAGE_URL) attributes['page.url'] = url.href;
    } catch {
      // The page address is optional.
    }
    return attributes;
  }

  function fieldAttributes(target) {
    return inputSession && inputSession.element === target
      ? inputSession.attributes
      : elementAttributes(target);
  }

  function isEditableTarget(target) {
    if (!(target instanceof Element)) return false;
    if (target.isContentEditable) return true;
    const tag = target.tagName.toLowerCase();
    if (tag === 'textarea' || tag === 'select') return true;
    if (tag !== 'input') return false;
    const type = (target.getAttribute('type') || 'text').toLowerCase();
    return ![
      'button',
      'submit',
      'reset',
      'image',
      'hidden',
      'file',
      'range',
      'color',
    ].includes(type);
  }

  function inputActionLabel(target) {
    const label = fieldLabel(target);
    const tag = target.tagName.toLowerCase();
    const type = tag === 'input' ? (target.getAttribute('type') || 'text').toLowerCase() : tag;
    if (tag === 'select' || type === 'checkbox' || type === 'radio') {
      return `Change "${label}"`;
    }
    return `Type into "${label}"`;
  }

  function isSubmitControl(target) {
    if (!(target instanceof Element)) return false;
    const control = target.closest('button, input[type="submit"], input[type="image"]');
    if (!control) return false;
    if (control.tagName.toLowerCase() === 'input') return true;
    const type = (control.getAttribute('type') || 'submit').toLowerCase();
    return type === 'submit';
  }

  function startAction(info, frames) {
    if (activeAction) {
      endAction(activeAction);
    }
    const traceId = randomHex(16);
    const rootSpanId = randomHex(8);
    const timestampMs = nowMs();
    const action = {
      traceId,
      rootSpanId,
      label: info.label,
      trigger: info.trigger,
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
      label: info.label,
      trigger: info.trigger,
      timestamp_ms: timestampMs,
      frames: frames || captureFrames(),
      attributes: { ...pageAttributes(), ...(info.attributes || {}) },
    });
    scheduleIdleEnd(action);
    return action;
  }

  function startInputSession(target) {
    if (
      activeAction &&
      inputSession &&
      inputSession.action === activeAction &&
      inputSession.element === target
    ) {
      touch(activeAction);
      return inputSession.action;
    }
    const attributes = elementAttributes(target);
    const action = startAction({
      label: inputActionLabel(target),
      trigger: target.id
        ? `${target.tagName.toLowerCase()}#${target.id}`
        : fieldLabel(target),
      attributes: { ...adapterUiAttributes(target), ...attributes },
    });
    inputSession = { action, element: target, attributes };
    return action;
  }

  function ensureAction() {
    if (activeAction) {
      touch(activeAction);
      return activeAction;
    }
    return null;
  }

  function postUiStep(action, kindName, name, attributes, frames, status, error) {
    if (!action) return;
    touch(action);
    const started = nowMs();
    postEvent({
      type: 'step',
      trace_id: action.traceId,
      span_id: randomHex(8),
      parent_span_id: action.rootSpanId,
      kind: 'ui.event',
      name: truncate(name, MAX_STEP_NAME),
      started_at_ms: started,
      duration_ms: 0,
      status: status || 'ok',
      error: error || null,
      attributes: {
        'engine.event': kindName,
        ...pageAttributes(),
        ...(attributes || {}),
      },
      frames: frames || [],
    });
  }

  function postStandaloneStep(kind, name, status, error, attributes, frames) {
    const traceId = activeAction ? activeAction.traceId : randomHex(16);
    const rootSpanId = activeAction ? activeAction.rootSpanId : randomHex(8);
    if (activeAction) touch(activeAction);
    const started = nowMs();
    postEvent({
      type: 'step',
      trace_id: traceId,
      span_id: randomHex(8),
      parent_span_id: rootSpanId,
      kind,
      name: truncate(name, MAX_STEP_NAME),
      started_at_ms: started,
      duration_ms: 0,
      status,
      error: error || null,
      attributes: attributes || {},
      frames: frames || [],
    });
  }

  function recordClick(event) {
    try {
      const target = event.target;
      if (!(target instanceof Element)) return;
      if (isEditableTarget(target)) {
        startInputSession(target);
        return;
      }
      if (
        activeAction &&
        inputSession &&
        inputSession.action === activeAction &&
        isSubmitControl(target)
      ) {
        const targetInfo = describeTarget(target);
        if (targetInfo) {
          postUiStep(
            activeAction,
            'click',
            targetInfo.label.replace(/^Click /, 'click '),
            { 'ui.target': targetInfo.trigger, ...elementAttributes(target) },
            captureFrames(),
          );
        }
        return;
      }
      const targetInfo = describeTarget(target);
      if (!targetInfo) return;
      inputSession = null;
      startAction({
        ...targetInfo,
        attributes: { ...adapterUiAttributes(target), ...elementAttributes(target) },
      });
    } catch {
      // The recorder must never interfere with the application.
    }
  }

  function recordFocus(event) {
    try {
      const target = event.target;
      if (!isEditableTarget(target)) return;
      const action = startInputSession(target);
      postUiStep(
        action,
        'focus',
        `focus "${fieldLabel(target)}"`,
        {
          'ui.target': fieldLabel(target),
          ...adapterUiAttributes(target),
          ...fieldAttributes(target),
        },
        captureFrames(),
      );
    } catch {
      // Never affect the application.
    }
  }

  function recordInput(event) {
    try {
      const target = event.target;
      if (!isEditableTarget(target)) return;
      const action = startInputSession(target);
      postUiStep(
        action,
        'input',
        `input "${fieldLabel(target)}"`,
        {
          'ui.target': fieldLabel(target),
          ...adapterUiAttributes(target),
          ...fieldAttributes(target),
        },
        [],
      );
    } catch {
      // Never affect the application.
    }
  }

  function recordChange(event) {
    try {
      const target = event.target;
      if (!isEditableTarget(target)) return;
      const action = startInputSession(target);
      postUiStep(
        action,
        'change',
        `change "${fieldLabel(target)}"`,
        { 'ui.target': fieldLabel(target), ...fieldAttributes(target) },
        [],
      );
    } catch {
      // Never affect the application.
    }
  }

  function recordSubmit(event) {
    try {
      const form = event.target;
      let label = 'form';
      if (form instanceof Element) {
        label =
          (form.getAttribute('aria-label') || '').trim() ||
          (form.getAttribute('name') || '').trim() ||
          form.id ||
          'form';
      }
      let action = activeAction;
      if (!action) {
        action = startAction({ label: `Submit "${label}"`, trigger: label });
      }
      postUiStep(
        action,
        'submit',
        `submit "${label}"`,
        { 'ui.target': label },
        captureFrames(),
      );
    } catch {
      // Never affect the application.
    }
  }

  function recordEnter(event) {
    try {
      if (event.key !== 'Enter' || event.isComposing) return;
      const target = event.target;
      if (!isEditableTarget(target)) return;
      if (!activeAction) {
        startInputSession(target);
      } else {
        touch(activeAction);
      }
      // Inside a form, Enter shows up as a submit. Without one, this step is
      // the only trace of what started the request.
      if (target.tagName.toLowerCase() === 'input' && !target.form) {
        postUiStep(
          activeAction,
          'enter',
          `press Enter in "${fieldLabel(target)}"`,
          { 'ui.target': fieldLabel(target), ...fieldAttributes(target) },
          captureFrames(),
        );
      }
    } catch {
      // Never affect the application.
    }
  }

  function recordNavigation(type, prefix) {
    try {
      const url = new URL(window.location.href);
      let action = activeAction;
      if (!action) {
        action = startAction({
          label: `${prefix || 'Navigate to'} "${url.pathname}${url.search}"`,
          trigger: url.pathname,
        });
      } else {
        touch(action);
      }
      postStandaloneStep(
        'navigation',
        `${prefix || 'Navigate to'} ${url.pathname}${url.search}`,
        'ok',
        null,
        {
          'navigation.type': type,
          'url.full': url.href,
        },
        captureFrames(),
      );
    } catch {
      // Never affect the application.
    }
  }

  function installNavigation() {
    try {
      for (const name of ['pushState', 'replaceState']) {
        const original = history[name];
        if (typeof original !== 'function') continue;
        history[name] = function engineHistoryState(...args) {
          const result = original.apply(this, args);
          try {
            recordNavigation(name === 'pushState' ? 'push' : 'replace');
          } catch {
            // Never affect history semantics.
          }
          return result;
        };
      }
      window.addEventListener('popstate', () => {
        try {
          recordNavigation('pop');
        } catch {
          // Never affect navigation.
        }
      });
      window.addEventListener('hashchange', () => {
        try {
          recordNavigation('hash');
        } catch {
          // Never affect navigation.
        }
      });
      if (document.referrer) {
        const referrer = new URL(document.referrer);
        if (referrer.origin === window.location.origin) {
          recordNavigation('load', 'Load');
        }
      }
    } catch {
      // Navigation instrumentation is best-effort.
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

  // Trace context is carried only to the preview proxy, in an origin-bound URL
  // prefix. The proxy strips the prefix and adds traceparent to the upstream
  // same-origin request. A browser redirect to another origin therefore never
  // receives traceparent, because the browser request never carried it.
  function tracePrefixedUrl(url, traceparent) {
    const prefixed = new URL(url.href);
    prefixed.pathname = `/_engine/trace/${traceparent}${url.pathname}`;
    return prefixed;
  }

  function fetchInputWithTrace(input, init, prefix) {
    if (input instanceof Request) {
      const base = new Request(prefix.toString(), input);
      const nextInit = init && typeof init === 'object' ? init : undefined;
      return { input: nextInit ? new Request(base, nextInit) : base, init: undefined };
    }
    return { input: prefix.toString(), init };
  }

  function postHttpStep(
    action,
    clientSpanId,
    method,
    url,
    startedAtMs,
    responseStatus,
    error,
    frames,
    traceInjected,
    xhr,
  ) {
    const endedAtMs = nowMs();
    const attributes = {
      'http.request.method': method,
      'url.full': url.href,
      'engine.trace.injected': traceInjected === true,
      'engine.xhr': xhr === true,
    };
    if (typeof responseStatus === 'number' && responseStatus > 0) {
      attributes['http.response.status_code'] = responseStatus;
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
      name: truncate(`${method} ${url.pathname}${url.search}`, MAX_STEP_NAME),
      started_at_ms: startedAtMs,
      duration_ms: Math.max(0, endedAtMs - startedAtMs),
      status: responseStatus && responseStatus > 0 ? 'ok' : 'error',
      error: errorMessage,
      attributes,
      frames,
    });
  }

  function finishFetch(action, clientSpanId, method, url, startedAtMs, response, error, frames, traceInjected, requestValues) {
    action.inFlight = Math.max(0, action.inFlight - 1);
    action.lastActivityAt = nowMs();
    try {
      postHttpStep(
        action,
        clientSpanId,
        method,
        url,
        startedAtMs,
        response ? response.status : 0,
        error,
        frames,
        traceInjected,
        false,
      );
      if (valuesMode) {
        void recordFetchValues(action, clientSpanId, requestValues, response);
      }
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
      frames = captureFrames();
      clientSpanId = randomHex(8);
    } catch {
      return originalFetch(input, init);
    }

    const startedAtMs = nowMs();
    action.inFlight += 1;
    action.lastActivityAt = startedAtMs;
    let requestValues = Promise.resolve([]);
    if (valuesMode) {
      try {
        requestValues = fetchRequestValues(input, init);
      } catch {
        requestValues = Promise.resolve([]);
      }
    }

    let nextInput = input;
    let nextInit = init;
    let traceInjected = false;
    if (sameOrigin(url)) {
      const traceparent = `00-${action.traceId}-${clientSpanId}-01`;
      try {
        const traced = fetchInputWithTrace(input, init, tracePrefixedUrl(url, traceparent));
        nextInput = traced.input;
        nextInit = traced.init;
        traceInjected = true;
      } catch {
        nextInput = input;
        nextInit = init;
        traceInjected = false;
      }
    }

    let result;
    try {
      result = originalFetch(nextInput, nextInit);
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
        traceInjected,
        requestValues,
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
            traceInjected,
            requestValues,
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
            traceInjected,
            requestValues,
          );
        },
      )
      .catch(() => {});
    return result;
  };

  function installXhr() {
    try {
      const OriginalXHR = window.XMLHttpRequest;
      if (typeof OriginalXHR !== 'function') return;
      const proto = OriginalXHR.prototype;
      const originalOpen = proto.open;
      const originalSend = proto.send;
      const originalSetRequestHeader = proto.setRequestHeader;
      if (
        typeof originalOpen !== 'function' ||
        typeof originalSend !== 'function' ||
        typeof originalSetRequestHeader !== 'function'
      ) {
        return;
      }
      const states = new WeakMap();

      function stateFor(xhr) {
        let state = states.get(xhr);
        if (!state) {
          state = { info: null, active: null };
          states.set(xhr, state);
        }
        return state;
      }

      function removeLoadEndListener(xhr, request) {
        try {
          if (request?.listener && typeof xhr.removeEventListener === 'function') {
            xhr.removeEventListener('loadend', request.listener);
          }
        } catch {
          // Listener cleanup is best-effort.
        }
      }

      function completeRequest(xhr, state, request, error) {
        if (!request || state.active !== request) return;
        state.active = null;
        removeLoadEndListener(xhr, request);
        try {
          request.action.inFlight = Math.max(0, request.action.inFlight - 1);
          request.action.lastActivityAt = nowMs();
          if (!request.spanId) {
            scheduleIdleEnd(request.action);
            return;
          }
          const responseStatus = error ? 0 : xhr.status;
          postHttpStep(
            request.action,
            request.spanId,
            request.info.method,
            request.info.url,
            request.startedAtMs,
            responseStatus,
            error || (responseStatus > 0 ? null : 'network error'),
            request.frames,
            request.traceInjected,
            true,
          );
          if (valuesMode) {
            const values = [...request.requestValues];
            try {
              const mediaType = xhr.getResponseHeader('content-type');
              if (
                (xhr.responseType === '' || xhr.responseType === 'text') &&
                isTextMediaType(mediaType)
              ) {
                values.push(
                  captureTextValue('response body', mediaType, xhr.responseText),
                );
              } else if (mediaType) {
                values.push(
                  captureBinaryValue(
                    'response body',
                    mediaType,
                    Number(xhr.getResponseHeader('content-length')),
                  ),
                );
              }
            } catch {
              // Body capture must never affect XHR completion.
            }
            postValuesEvent(request.action, request.spanId, values);
          }
          scheduleIdleEnd(request.action);
        } catch {
          // Never affect the request completion.
        }
      }

      proto.setRequestHeader = function engineXhrSetRequestHeader(name, value) {
        try {
          const state = states.get(this);
          if (state?.info && String(name).toLowerCase() === 'content-type') {
            state.info.contentType = String(value);
          }
        } catch {
          // Ignore value metadata failures.
        }
        return originalSetRequestHeader.call(this, name, value);
      };
      proto.open = function engineXhrOpen(method, url, ...rest) {
        let actualUrl = url;
        let info = null;
        try {
          const resolved = new URL(String(url), window.location.href);
          const action = activeAction;
          let spanId = null;
          let traceInjected = false;
          if (action && sameOrigin(resolved) && !isEngineRequest(resolved)) {
            spanId = randomHex(8);
            const traceparent = `00-${action.traceId}-${spanId}-01`;
            actualUrl = tracePrefixedUrl(resolved, traceparent).toString();
            traceInjected = true;
          }
          info = {
            method: String(method).toUpperCase(),
            url: resolved,
            action,
            spanId,
            traceInjected,
          };
        } catch {
          info = null;
        }
        const result = originalOpen.call(this, method, actualUrl, ...rest);
        const state = stateFor(this);
        if (state.active) {
          // open() aborts any in-flight request. Finish it here so its old
          // loadend closure cannot later record the next request's status.
          completeRequest(
            this,
            state,
            state.active,
            new Error('request aborted by XMLHttpRequest.open'),
          );
        }
        state.info = info;
        return result;
      };
      proto.send = function engineXhrSend(body) {
        const state = stateFor(this);
        const info = state.info;
        // open() may happen while one Action is active and send() after that
        // Action has ended. Do not attach the request to an ended Action.
        const storedAction = info && info.action;
        const action =
          storedAction && !storedAction.ended ? storedAction : activeAction;
        let requestValues = [];
        let request = null;
        try {
          if (valuesMode && info) {
            try {
              requestValues = requestValueFromBody(
                body,
                info.contentType ?? null,
                'request body',
              );
            } catch {
              requestValues = [];
            }
          }
          if (action && info && !state.active) {
            const frames = captureFrames();
            const spanId = info.spanId ?? randomHex(8);
            const startedAtMs = nowMs();
            action.inFlight += 1;
            action.lastActivityAt = startedAtMs;
            const traceInjected = info.traceInjected === true;
            request = {
              action,
              spanId,
              startedAtMs,
              frames,
              traceInjected,
              info,
              requestValues,
              listener: null,
            };
            if (typeof this.addEventListener === 'function') {
              request.listener = () => {
                try {
                  completeRequest(this, state, request, null);
                } catch {
                  // Never affect the request completion.
                }
              };
              this.addEventListener('loadend', request.listener, { once: true });
              state.active = request;
            } else {
              action.inFlight = Math.max(0, action.inFlight - 1);
              request = null;
            }
          }
          const result = originalSend.call(this, body);
          return result;
        } catch (error) {
          if (request && state.active === request) {
            state.active = null;
            removeLoadEndListener(this, request);
            request.action.inFlight = Math.max(0, request.action.inFlight - 1);
            try {
              touch(request.action);
            } catch {
              // Ignore recorder cleanup failures.
            }
          }
          throw error;
        }
      };
    } catch {
      // XHR instrumentation is best-effort.
    }
  }

  function installWebSocket() {
    try {
      const OriginalWebSocket = window.WebSocket;
      if (typeof OriginalWebSocket !== 'function') return;
      const WrappedWebSocket = new Proxy(OriginalWebSocket, {
        construct(target, args, newTarget) {
          const socket = Reflect.construct(target, args, newTarget);
          try {
            const action = activeAction;
            if (action) {
              const url = new URL(String(args[0]), window.location.href);
              const frames = captureFrames();
              const record = (name, attributes, framesForStep, status, error) => {
                try {
                  touch(action);
                  postEvent({
                    type: 'step',
                    trace_id: action.traceId,
                    span_id: randomHex(8),
                    parent_span_id: action.rootSpanId,
                    kind: 'web_socket',
                    name: truncate(name, MAX_STEP_NAME),
                    started_at_ms: nowMs(),
                    duration_ms: 0,
                    status: status || 'ok',
                    error: error || null,
                    attributes: {
                      'network.protocol.name': 'websocket',
                      'url.full': url.href,
                      ...attributes,
                    },
                    frames: framesForStep || [],
                  });
                } catch {
                  // Never affect WebSocket delivery.
                }
              };
              socket.addEventListener('open', () => {
                record(
                  `WebSocket open ${url.pathname}${url.search}`,
                  { 'engine.event': 'open' },
                  frames,
                );
              });
              socket.addEventListener('message', (event) => {
                const type = typeof event.data === 'string' ? 'text' : 'binary';
                let bytes = 0;
                try {
                  bytes =
                    typeof event.data === 'string'
                      ? event.data.length
                      : event.data && typeof event.data.size === 'number'
                        ? event.data.size
                        : 0;
                } catch {
                  bytes = 0;
                }
                record(
                  `WebSocket message ${url.pathname}`,
                  {
                    'engine.event': 'message',
                    'websocket.message.type': type,
                    'websocket.message.bytes': bytes,
                  },
                  [],
                );
              });
              socket.addEventListener('close', (event) => {
                record(
                  `WebSocket close ${url.pathname}`,
                  {
                    'engine.event': 'close',
                    'websocket.close.code': event.code,
                    'websocket.close.was_clean': event.wasClean,
                  },
                  [],
                );
              });
              socket.addEventListener('error', () => {
                record(
                  `WebSocket error ${url.pathname}`,
                  { 'engine.event': 'error' },
                  [],
                  'error',
                  'WebSocket error',
                );
              });
            }
          } catch {
            // Never affect WebSocket construction.
          }
          return socket;
        },
      });
      window.WebSocket = WrappedWebSocket;
    } catch {
      // WebSocket instrumentation is best-effort.
    }
  }

  function stringifyConsoleArg(value) {
    if (typeof value === 'string') return value;
    if (value instanceof Error) return value.stack || value.message;
    try {
      return JSON.stringify(value);
    } catch {
      return String(value);
    }
  }

  function installErrors() {
    try {
      console.error = function engineConsoleError(...args) {
        try {
          const message = args.map(stringifyConsoleArg).join(' ');
          const error = args.find((value) => value instanceof Error);
          postStandaloneStep(
            'console',
            `console.error: ${message}`,
            'error',
            error ? error.message : truncate(message, MAX_STEP_NAME),
            {
              'engine.event': 'console.error',
              'log.severity': 'error',
            },
            error ? parseStackFrames(error.stack) : captureFrames(),
          );
        } catch {
          // Never affect console behavior.
        }
        return originalConsoleError(...args);
      };
      window.addEventListener(
        'error',
        (event) => {
          try {
            const error = event.error;
            const message = (error && error.message) || event.message || 'Unknown error';
            const frames = error && error.stack ? parseStackFrames(error.stack) : captureFrames();
            postStandaloneStep(
              'error',
              `Window error: ${message}`,
              'error',
              error ? error.message : message,
              {
                'engine.event': 'window.error',
                'error.type': error ? error.name : 'ErrorEvent',
              },
              frames,
            );
          } catch {
            // Never affect window error handling.
          }
        },
        true,
      );
      window.addEventListener('unhandledrejection', (event) => {
        try {
          const reason = event.reason;
          const message =
            reason && reason.message
              ? reason.message
              : typeof reason === 'string'
                ? reason
                : 'Unhandled rejection';
          postStandaloneStep(
            'error',
            `Unhandled rejection: ${message}`,
            'error',
            reason && reason.message ? reason.message : message,
            {
              'engine.event': 'unhandledrejection',
              'error.type': reason && reason.name ? reason.name : 'UnhandledRejection',
            },
            reason && reason.stack ? parseStackFrames(reason.stack) : [],
          );
        } catch {
          // Never affect rejection handling.
        }
      });
    } catch {
      // Error instrumentation is best-effort.
    }
  }

  function installUnloadFlush() {
    try {
      const finish = () => {
        try {
          if (activeAction) {
            endAction(activeAction);
          }
        } catch {
          // Best-effort flush.
        }
        flushPending();
      };
      window.addEventListener('pagehide', finish);
      window.addEventListener('beforeunload', finish);
      document.addEventListener('visibilitychange', () => {
        try {
          if (document.visibilityState === 'hidden') {
            flushPending();
          }
        } catch {
          // Never affect visibility semantics.
        }
      });
    } catch {
      // Unload instrumentation is best-effort.
    }
  }

  try {
    document.addEventListener('click', recordClick, true);
    document.addEventListener('focusin', recordFocus, true);
    document.addEventListener('input', recordInput, true);
    document.addEventListener('change', recordChange, true);
    document.addEventListener('submit', recordSubmit, true);
    document.addEventListener('keydown', recordEnter, true);
    installNavigation();
    installXhr();
    installWebSocket();
    installErrors();
    installUnloadFlush();
  } catch {
    // The recorder must never interfere with the application.
  }
})();
