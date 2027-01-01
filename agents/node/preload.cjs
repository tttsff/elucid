'use strict';
// Elucid Node.js preload guard. Elucid sets
//   NODE_OPTIONS=--require <this file>
//   ENGINE_NODE_REGISTER=<agent register.cjs>
// NODE_OPTIONS is inherited by every Node child process (npm, package scripts,
// tools). A missing or broken `--require` target makes Node exit before the
// application runs, so this guard loads the real agent only when it exists and
// swallows every load error. Without Elucid's environment it does nothing.
try {
  const target = process.env.ENGINE_NODE_REGISTER;
  if (target && require('node:fs').statSync(target, { throwIfNoEntry: false })?.isFile()) {
    require(target);
  }
} catch (error) {
  try {
    process.stderr.write(`[elucid-node] tracing disabled: ${error && error.message ? error.message : error}\n`);
  } catch {
    // Never throw from the preload.
  }
}
