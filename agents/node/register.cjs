'use strict';
// Elucid Node.js tracing agent. Loaded with `node --require <this file>`.
//
// Contract: this file must never stop, delay or crash the host process. Every
// failure is reported on stderr with the `[elucid-node]` prefix and the
// application keeps running without tracing. Child processes that are not the
// traced application (npm, node_modules binaries, NODE_OPTIONS carriers that
// cannot load this file) are left alone.

const path = require('node:path');
const fs = require('node:fs');
const Module = require('node:module');

const AGENT_ID = 'engine-node';
const AGENT_VERSION = '0.1.0';
const PROTOCOL_VERSION = 1;
const STARTED = Symbol.for('elucid.node.started');

function warn(message) {
  try {
    process.stderr.write(`[elucid-node] ${message}\n`);
  } catch {
    // stderr may be closed; never throw from the agent.
  }
}

function realpath(value) {
  try {
    return fs.realpathSync.native(value);
  } catch {
    return path.resolve(value);
  }
}

function inside(child, parent) {
  const relative = path.relative(parent, child);
  return relative === '' || (!relative.startsWith('..') && !path.isAbsolute(relative));
}

// Tools that run on Node but are not the user's application. Tracing them adds
// noise and start-up cost; npm in particular spawns the real application.
const TOOL_ENTRY_POINTS = [
  /[\\/]npm-cli\.js$/,
  /[\\/]npx-cli\.js$/,
  /[\\/]node_modules[\\/]npm[\\/]/,
  /[\\/]node_modules[\\/]corepack[\\/]/,
  /[\\/]yarn(?:\.js|\.cjs)?$/,
  /[\\/]pnpm(?:\.cjs|\.mjs)?$/,
  /[\\/]corepack(?:\.js)?$/,
];

function mainEntry() {
  const entry = process.argv[1];
  if (!entry) return null;
  return realpath(path.resolve(entry));
}

function shouldTrace(projectRoot) {
  const entry = mainEntry();
  if (!entry) {
    // `node -e`, `node -p` and REPL have no application entry point.
    return false;
  }
  if (TOOL_ENTRY_POINTS.some((pattern) => pattern.test(entry))) return false;
  // A binary from node_modules (vite, next, jest, eslint, ...) is traced only
  // when it is the launched entry point of the project itself.
  if (entry.split(path.sep).includes('node_modules') && !inside(entry, projectRoot)) return false;
  return true;
}

function loadOpenTelemetry() {
  const agentRoot = __dirname;
  const agentRequire = Module.createRequire(path.join(agentRoot, 'package.json'));
  return {
    agentRoot,
    api: agentRequire('@opentelemetry/api'),
    core: agentRequire('@opentelemetry/core'),
    resources: agentRequire('@opentelemetry/resources'),
    contextAsyncHooks: agentRequire('@opentelemetry/context-async-hooks'),
    sdkTrace: agentRequire('@opentelemetry/sdk-trace'),
    otlp: agentRequire('@opentelemetry/exporter-trace-otlp-http'),
    instrumentation: agentRequire('@opentelemetry/instrumentation'),
    instrumentations: [
      ['@opentelemetry/instrumentation-http', 'HttpInstrumentation', {
        ignoreIncomingRequestHook: (request) => {
          const url = request.url || '';
          return url === '/favicon.ico' || url.startsWith('/__elucid');
        },
        // Outgoing calls without a parent span (start-up, timers) are not part
        // of any request; keep them out of the Story list.
        requireParentforOutgoingSpans: true,
        headersToSpanAttributes: { client: { requestHeaders: [], responseHeaders: [] }, server: { requestHeaders: [], responseHeaders: [] } },
      }],
      ['@opentelemetry/instrumentation-undici', 'UndiciInstrumentation', { requireParentforSpans: true }],
      ['@opentelemetry/instrumentation-express', 'ExpressInstrumentation', {}],
      ['@opentelemetry/instrumentation-koa', 'KoaInstrumentation', {}],
      ['@opentelemetry/instrumentation-nestjs-core', 'NestInstrumentation', {}],
      ['@opentelemetry/instrumentation-pg', 'PgInstrumentation', { ignoreConnectSpans: true, requireParentSpan: true }],
      ['@opentelemetry/instrumentation-mysql2', 'MySQL2Instrumentation', {}],
      ['@opentelemetry/instrumentation-mysql', 'MySQLInstrumentation', {}],
      ['@opentelemetry/instrumentation-mongodb', 'MongoDBInstrumentation', { requireParentSpan: true }],
      ['@opentelemetry/instrumentation-redis', 'RedisInstrumentation', { requireParentSpan: true }],
      ['@opentelemetry/instrumentation-ioredis', 'IORedisInstrumentation', { requireParentSpan: true }],
    ].map(([pkg, exportName, config]) => {
      const loaded = agentRequire(pkg);
      const Constructor = loaded[exportName];
      return new Constructor(config);
    }),
  };
}

function registerEsmHook(otel) {
  // CommonJS modules are patched through require-in-the-middle. ES modules
  // need import-in-the-middle's loader hook, restricted to the modules the
  // instrumentations actually patch so nothing else pays for wrapping.
  const include = new Set();
  for (const item of otel.instrumentations) {
    for (const definition of item.getModuleDefinitions()) {
      if (definition && typeof definition.name === 'string') include.add(definition.name);
    }
  }
  const names = [...include];
  const iitm = Module.createRequire(path.join(otel.agentRoot, 'package.json'));
  const { register, supportsSyncHooks } = iitm('import-in-the-middle/register-hooks.mjs');
  if (supportsSyncHooks()) {
    register({ include: names });
    return;
  }
  const moduleApi = require('node:module');
  moduleApi.register('import-in-the-middle/hook.mjs', pathToFileUrl(path.join(otel.agentRoot, 'register.cjs')), {
    parentURL: pathToFileUrl(path.join(otel.agentRoot, 'register.cjs')),
    data: { include: names, exclude: [] },
  });
}

function pathToFileUrl(file) {
  return require('node:url').pathToFileURL(file).href;
}

// Elucid reads the older stable names: `db.statement` is the key whose SQL
// literals are masked before storage, and `db.system`/`http.method` feed the
// AI field selection. Current instrumentations emit the new names, so both are
// exported.
const LEGACY_ALIASES = [
  ['db.query.text', 'db.statement'],
  ['db.system.name', 'db.system'],
  ['db.operation.name', 'db.operation'],
  ['http.request.method', 'http.method'],
  ['http.response.status_code', 'http.status_code'],
  ['url.full', 'http.url'],
];

function aliasProcessor() {
  return {
    onStart() {},
    onEnd(span) {
      try {
        const attributes = span.attributes || {};
        for (const [from, to] of LEGACY_ALIASES) {
          if (attributes[from] !== undefined && attributes[to] === undefined) {
            span.attributes[to] = attributes[from];
          }
        }
        if (attributes['url.path'] !== undefined && attributes['http.target'] === undefined) {
          span.attributes['http.target'] = attributes['url.path'];
        }
      } catch {
        // Aliases are best effort.
      }
    },
    forceFlush() {
      return Promise.resolve();
    },
    shutdown() {
      return Promise.resolve();
    },
  };
}

function announce(endpoint, token) {
  if (!endpoint || !token) return;
  let url;
  try {
    url = new URL(endpoint);
  } catch {
    return;
  }
  if (!['127.0.0.1', 'localhost', '[::1]', '::1'].includes(url.hostname)) return;
  const body = JSON.stringify({
    agentId: AGENT_ID,
    agentVersion: AGENT_VERSION,
    protocolVersion: PROTOCOL_VERSION,
    pid: process.pid,
    attributes: { vendor: 'engine', instrumentation: 'node' },
  });
  const request = require('node:http').request(
    url,
    {
      method: 'POST',
      headers: {
        'content-type': 'application/json',
        authorization: `Bearer ${token}`,
        'content-length': Buffer.byteLength(body),
      },
      timeout: 2000,
    },
    (response) => response.resume(),
  );
  request.on('error', () => {});
  request.on('timeout', () => request.destroy());
  request.end(body);
}

function start() {
  if (globalThis[STARTED]) return;
  globalThis[STARTED] = true;
  const env = process.env;
  if (env.ENGINE_NODE_TRACING === 'off') return;
  const endpoint = env.ENGINE_OTLP_ENDPOINT;
  const token = env.ENGINE_OTLP_TOKEN;
  if (!endpoint || !token) return;
  const projectRoot = realpath(env.ENGINE_PROJECT_ROOT || process.cwd());
  if (!shouldTrace(projectRoot)) return;

  const otel = loadOpenTelemetry();
  const { api, core, resources, sdkTrace } = otel;

  const contextManager = new otel.contextAsyncHooks.AsyncLocalStorageContextManager();
  contextManager.enable();
  api.context.setGlobalContextManager(contextManager);
  api.propagation.setGlobalPropagator(
    new core.CompositePropagator({
      propagators: [new core.W3CTraceContextPropagator(), new core.W3CBaggagePropagator()],
    }),
  );

  const serviceName = env.ENGINE_NODE_SERVICE_NAME || path.basename(projectRoot) || 'node';
  const resource = resources.defaultResource().merge(
    resources.resourceFromAttributes({
      'service.name': serviceName,
      'engine.session.id': env.ENGINE_SESSION_ID || '',
      'engine.adapter.id': 'node',
      'engine.adapter.version': AGENT_VERSION,
      'engine.agent.id': AGENT_ID,
      'engine.agent.version': AGENT_VERSION,
    }),
  );
  const exporter = new otel.otlp.OTLPTraceExporter({
    url: endpoint,
    headers: { authorization: `Bearer ${token}` },
    timeoutMillis: 5000,
  });
  const provider = new sdkTrace.TracerProvider({
    resource,
    spanProcessors: [
      aliasProcessor(),
      new sdkTrace.SimpleSpanProcessor({ exporter }),
    ],
  });
  api.trace.setGlobalTracerProvider(provider);

  registerEsmHook(otel);
  otel.instrumentation.registerInstrumentations({
    instrumentations: otel.instrumentations,
    tracerProvider: provider,
  });

  // Each span is exported when it ends, so stopping the process loses at most
  // the requests still in flight. No signal handlers or exit hooks are
  // installed: the application keeps its own shutdown behaviour.
  announce(env.ENGINE_AGENT_ENDPOINT, env.ENGINE_AGENT_TOKEN);
}

try {
  start();
} catch (error) {
  warn(`tracing disabled: ${error && error.message ? error.message : error}`);
}
