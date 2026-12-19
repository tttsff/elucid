import { randomBytes } from 'node:crypto';
import { createReadStream, statSync } from 'node:fs';
import { createServer } from 'node:http';
import { dirname, extname, resolve, sep } from 'node:path';
import { DatabaseSync } from 'node:sqlite';
import { fileURLToPath } from 'node:url';

const fixtureDir = dirname(fileURLToPath(import.meta.url));
const distDir = resolve(fixtureDir, 'dist');
const requestedPort = Number(process.env.PORT ?? 8787);
const otlpEndpoint = process.env.ENGINE_OTLP_ENDPOINT;
const otlpToken = process.env.ENGINE_OTLP_TOKEN;
const exportEnabled = Boolean(otlpEndpoint && otlpToken);

// These point at the route handler and the SQL call below. Keep them in sync.
const SERVER_SOURCE_LINE = 175;
const SQL_SOURCE_LINE = 190;

const contentTypes = new Map([
  ['.html', 'text/html; charset=utf-8'],
  ['.js', 'text/javascript; charset=utf-8'],
  ['.mjs', 'text/javascript; charset=utf-8'],
  ['.css', 'text/css; charset=utf-8'],
  ['.map', 'application/json; charset=utf-8'],
  ['.json', 'application/json; charset=utf-8'],
  ['.svg', 'image/svg+xml'],
  ['.png', 'image/png'],
  ['.jpg', 'image/jpeg'],
  ['.jpeg', 'image/jpeg'],
  ['.ico', 'image/x-icon'],
  ['.woff2', 'font/woff2'],
]);

const db = new DatabaseSync(':memory:');
db.exec(`
  CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    item TEXT NOT NULL,
    total REAL NOT NULL
  );
  INSERT INTO orders (id, item, total)
  VALUES (1, 'Espresso beans', 42.5);
`);

function nowUnixNanos() {
  return BigInt(Date.now()) * 1_000_000n;
}

function randomId(byteLength) {
  return randomBytes(byteLength).toString('hex');
}

function parseTraceparent(header) {
  if (typeof header !== 'string') return null;
  const match = /^00-([0-9a-f]{32})-([0-9a-f]{16})-([0-9a-f]{2})$/i.exec(
    header.trim(),
  );
  if (!match) return null;
  const [, traceId, parentSpanId] = match;
  if (/^0+$/.test(traceId) || /^0+$/.test(parentSpanId)) return null;
  return {
    traceId: traceId.toLowerCase(),
    parentSpanId: parentSpanId.toLowerCase(),
  };
}

function stringAttribute(key, value) {
  return { key, value: { stringValue: String(value) } };
}

function intAttribute(key, value) {
  return { key, value: { intValue: String(value) } };
}

async function exportSpans(spans) {
  if (!exportEnabled) return;
  const payload = {
    resourceSpans: [
      {
        resource: {
          attributes: [stringAttribute('service.name', 'fixture-web-sql')],
        },
        scopeSpans: [
          {
            scope: { name: 'fixture-web-sql' },
            spans,
          },
        ],
      },
    ],
  };

  try {
    const response = await fetch(otlpEndpoint, {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        authorization: `Bearer ${otlpToken}`,
      },
      body: JSON.stringify(payload),
      signal: AbortSignal.timeout(2000),
    });
    if (!response.ok) {
      console.error(`OTLP export returned ${response.status}`);
    }
  } catch (error) {
    console.error(
      `OTLP export failed: ${error instanceof Error ? error.message : error}`,
    );
  }
}

function sendJson(response, statusCode, body) {
  const payload = JSON.stringify(body);
  response.writeHead(statusCode, {
    'content-type': 'application/json; charset=utf-8',
    'content-length': Buffer.byteLength(payload),
    'cache-control': 'no-store',
  });
  response.end(payload);
}

function sendText(response, statusCode, message) {
  response.writeHead(statusCode, {
    'content-type': 'text/plain; charset=utf-8',
    'content-length': Buffer.byteLength(message),
    'cache-control': 'no-store',
  });
  response.end(message);
}

function serveStatic(request, response, pathname) {
  let relativePath;
  try {
    relativePath = decodeURIComponent(pathname);
  } catch {
    sendText(response, 400, 'bad path');
    return;
  }
  const requestedPath = relativePath === '/' ? '/index.html' : relativePath;
  const filePath = resolve(distDir, `.${requestedPath}`);
  if (!filePath.startsWith(`${distDir}${sep}`)) {
    sendText(response, 404, 'not found');
    return;
  }

  let stats;
  try {
    stats = statSync(filePath);
  } catch {
    sendText(response, 404, 'not found');
    return;
  }
  if (!stats.isFile()) {
    sendText(response, 404, 'not found');
    return;
  }

  response.writeHead(200, {
    'content-type':
      contentTypes.get(extname(filePath).toLowerCase()) ??
      'application/octet-stream',
    'content-length': stats.size,
    'cache-control': 'no-cache',
  });
  if (request.method === 'HEAD') {
    response.end();
    return;
  }
  createReadStream(filePath)
    .on('error', () => response.destroy())
    .pipe(response);
}

async function handleOrderRequest(request, response) {
  const trace = parseTraceparent(request.headers.traceparent);
  const traceId = trace?.traceId ?? randomId(16);
  const serverSpanId = randomId(8);
  const dbSpanId = randomId(8);
  const serverStart = nowUnixNanos();
  let dbStart = serverStart;
  let dbEnd = serverStart;
  let statusCode = 200;
  let queryStatus = 1;
  let errorMessage;
  let body;

  try {
    dbStart = nowUnixNanos();
    const row = db.prepare('SELECT id, item, total FROM orders WHERE id = ?').get(1);
    dbEnd = nowUnixNanos();
    if (!row) {
      statusCode = 404;
      body = { error: 'order not found' };
    } else {
      body = { id: row.id, item: row.item, total: row.total };
    }
  } catch (error) {
    dbEnd = nowUnixNanos();
    statusCode = 500;
    queryStatus = 2;
    errorMessage = error instanceof Error ? error.message : String(error);
    body = { error: 'order query failed' };
  }

  const serverEnd = nowUnixNanos();
  const serverStatus = statusCode >= 500 ? 2 : 1;
  const serverAttributes = [
    stringAttribute('http.request.method', request.method ?? 'GET'),
    stringAttribute('url.path', '/api/orders/1'),
    intAttribute('http.response.status_code', statusCode),
    stringAttribute('code.filepath', 'server.mjs'),
    intAttribute('code.lineno', SERVER_SOURCE_LINE),
  ];
  const dbAttributes = [
    stringAttribute('db.system', 'sqlite'),
    stringAttribute('db.statement', 'SELECT id, item, total FROM orders WHERE id = ?'),
    stringAttribute('code.filepath', 'server.mjs'),
    intAttribute('code.lineno', SQL_SOURCE_LINE),
  ];
  const spans = [
    {
      traceId,
      spanId: serverSpanId,
      ...(trace?.parentSpanId ? { parentSpanId: trace.parentSpanId } : {}),
      name: 'GET /api/orders/1',
      kind: 2,
      startTimeUnixNano: serverStart.toString(),
      endTimeUnixNano: serverEnd.toString(),
      attributes: serverAttributes,
      status: errorMessage
        ? { code: serverStatus, message: errorMessage }
        : { code: serverStatus },
    },
    {
      traceId,
      spanId: dbSpanId,
      parentSpanId: serverSpanId,
      name: 'SELECT order',
      kind: 1,
      startTimeUnixNano: dbStart.toString(),
      endTimeUnixNano: dbEnd.toString(),
      attributes: dbAttributes,
      status: { code: queryStatus },
    },
  ];

  try {
    await exportSpans(spans);
  } catch (error) {
    console.error(
      `OTLP export unexpectedly failed: ${error instanceof Error ? error.message : error}`,
    );
  }
  sendJson(response, statusCode, body);
}

const server = createServer((request, response) => {
  let url;
  try {
    url = new URL(request.url ?? '/', 'http://127.0.0.1');
  } catch {
    sendText(response, 400, 'bad request');
    return;
  }

  if (url.pathname === '/api/orders/1') {
    if (request.method !== 'GET') {
      sendJson(response, 405, { error: 'method not allowed' });
      return;
    }
    void handleOrderRequest(request, response).catch((error) => {
      console.error(error);
      if (!response.headersSent) {
        sendJson(response, 500, { error: 'internal server error' });
      } else {
        response.destroy();
      }
    });
    return;
  }

  if (request.method !== 'GET' && request.method !== 'HEAD') {
    sendText(response, 405, 'method not allowed');
    return;
  }
  serveStatic(request, response, url.pathname);
});

server.listen(requestedPort, '127.0.0.1', () => {
  const address = server.address();
  const port = typeof address === 'object' && address ? address.port : requestedPort;
  console.log(`fixture listening on http://127.0.0.1:${port}`);
});
