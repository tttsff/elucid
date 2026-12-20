import { createHash } from 'node:crypto';
import { createReadStream, statSync } from 'node:fs';
import { createServer } from 'node:http';
import { dirname, extname, resolve, sep } from 'node:path';
import { fileURLToPath } from 'node:url';

const fixtureDir = dirname(fileURLToPath(import.meta.url));
const distDir = resolve(fixtureDir, 'dist');
const requestedPort = Number(process.env.PORT ?? 8788);
const websocketGuid = '258EAFA5-E914-47DA-95CA-C5AB0DC85B11';

const contentTypes = new Map([
  ['.html', 'text/html; charset=utf-8'],
  ['.js', 'text/javascript; charset=utf-8'],
  ['.mjs', 'text/javascript; charset=utf-8'],
  ['.css', 'text/css; charset=utf-8'],
  ['.map', 'application/json; charset=utf-8'],
  ['.json', 'application/json; charset=utf-8'],
  ['.svg', 'image/svg+xml'],
]);

function sendJson(response, status, value) {
  response.writeHead(status, {
    'content-type': 'application/json; charset=utf-8',
    'cache-control': 'no-store',
  });
  response.end(JSON.stringify(value));
}

async function readBody(request) {
  const chunks = [];
  for await (const chunk of request) chunks.push(chunk);
  return Buffer.concat(chunks).toString('utf8');
}

async function handleRequest(request, response) {
  const url = new URL(request.url ?? '/', 'http://127.0.0.1');
  if (url.pathname === '/api/customer' && request.method === 'POST') {
    try {
      const payload = JSON.parse((await readBody(request)) || '{}');
      sendJson(response, 200, {
        ok: true,
        name: typeof payload.name === 'string' ? payload.name : '',
        traceparent: request.headers.traceparent ?? null,
      });
    } catch {
      sendJson(response, 400, { ok: false });
    }
    return;
  }

  if (url.pathname === '/api/no-content-type' && request.method === 'GET') {
    response.writeHead(200, { 'cache-control': 'no-store' });
    response.end('plain-without-content-type');
    return;
  }

  if (url.pathname === '/api/stream' && request.method === 'GET') {
    response.writeHead(200, {
      'content-type': 'text/event-stream; charset=utf-8',
      'cache-control': 'no-store',
    });
    response.end('data: stream-event\n\n');
    return;
  }

  if (url.pathname === '/redirect-cross-origin') {
    response.writeHead(302, {
      location: 'http://127.0.0.1:8789/redirected',
      'cache-control': 'no-store',
    });
    response.end();
    return;
  }

  if (request.method !== 'GET' && request.method !== 'HEAD') {
    sendJson(response, 405, { ok: false });
    return;
  }

  let relative = decodeURIComponent(url.pathname);
  if (relative === '/') relative = '/index.html';
  const candidate = resolve(distDir, `.${relative}`);
  let path = candidate;
  let stat = null;
  try {
    stat = statSync(path);
  } catch {
    // SPA fallback below.
  }
  if (!stat || !stat.isFile()) {
    path = resolve(distDir, 'index.html');
    stat = statSync(path);
  }
  if (!path.startsWith(distDir + sep)) {
    sendJson(response, 403, { ok: false });
    return;
  }
  const type = contentTypes.get(extname(path)) ?? 'application/octet-stream';
  response.writeHead(200, {
    'content-type': type,
    'content-length': stat.size,
    'cache-control': 'no-store',
  });
  if (request.method === 'HEAD') {
    response.end();
    return;
  }
  createReadStream(path).pipe(response);
}

function encodeFrame(opcode, payload) {
  const length = payload.length;
  let header;
  if (length < 126) {
    header = Buffer.from([0x80 | opcode, length]);
  } else if (length < 65536) {
    header = Buffer.alloc(4);
    header[0] = 0x80 | opcode;
    header[1] = 126;
    header.writeUInt16BE(length, 2);
  } else {
    header = Buffer.alloc(10);
    header[0] = 0x80 | opcode;
    header[1] = 127;
    header.writeBigUInt64BE(BigInt(length), 2);
  }
  return Buffer.concat([header, payload]);
}

function handleUpgrade(request, socket) {
  const url = new URL(request.url ?? '/', 'http://127.0.0.1');
  const key = request.headers['sec-websocket-key'];
  if (url.pathname !== '/socket' || typeof key !== 'string' || !key) {
    socket.destroy();
    return;
  }
  const accept = createHash('sha1')
    .update(`${key}${websocketGuid}`)
    .digest('base64');
  socket.write(
    `HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: ${accept}\r\n\r\n`,
  );
  let buffer = Buffer.alloc(0);
  socket.on('data', (chunk) => {
    buffer = Buffer.concat([buffer, chunk]);
    while (buffer.length >= 2) {
      const first = buffer[0];
      const second = buffer[1];
      const opcode = first & 0x0f;
      const masked = (second & 0x80) !== 0;
      let length = second & 0x7f;
      let offset = 2;
      if (length === 126) {
        if (buffer.length < 4) return;
        length = buffer.readUInt16BE(2);
        offset = 4;
      } else if (length === 127) {
        if (buffer.length < 10) return;
        length = Number(buffer.readBigUInt64BE(2));
        offset = 10;
      }
      const maskLength = masked ? 4 : 0;
      if (buffer.length < offset + maskLength + length) return;
      const mask = masked ? buffer.subarray(offset, offset + 4) : null;
      offset += maskLength;
      const payload = Buffer.from(buffer.subarray(offset, offset + length));
      if (mask) {
        for (let index = 0; index < payload.length; index += 1) {
          payload[index] ^= mask[index % 4];
        }
      }
      buffer = buffer.subarray(offset + length);
      if (opcode === 0x8) {
        socket.end();
        return;
      }
      if (opcode === 0x9) {
        socket.write(encodeFrame(0xa, payload));
      } else if (opcode === 0x1 || opcode === 0x2) {
        socket.write(encodeFrame(opcode, payload));
      }
    }
  });
  socket.on('error', () => socket.destroy());
}

const server = createServer((request, response) => {
  void handleRequest(request, response).catch(() => {
    if (!response.headersSent) {
      sendJson(response, 500, { ok: false });
    } else {
      response.end();
    }
  });
});
server.on('upgrade', handleUpgrade);
server.listen(requestedPort, '127.0.0.1', () => {
  const address = server.address();
  const port = typeof address === 'object' && address ? address.port : requestedPort;
  console.log(`http://127.0.0.1:${port}`);
});
