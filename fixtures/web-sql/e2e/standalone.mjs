import { spawn } from 'node:child_process';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const fixtureRoot = path.dirname(path.dirname(fileURLToPath(import.meta.url)));

function waitForServerUrl(child) {
  return new Promise((resolve, reject) => {
    let stdout = '';
    let stderr = '';
    let settled = false;
    const timer = setTimeout(() => {
      finish(new Error(`server did not print a listening URL in time\n${stderr}`));
    }, 10_000);
    const finish = (error, url) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      if (error) {
        reject(error);
      } else {
        resolve(url);
      }
    };
    child.stdout.on('data', (chunk) => {
      stdout += chunk.toString();
      const match = stdout.match(/http:\/\/127\.0\.0\.1:\d+/);
      if (match) finish(null, match[0]);
    });
    child.stderr.on('data', (chunk) => {
      stderr += chunk.toString();
    });
    child.once('error', (error) => finish(error));
    child.once('exit', (code, signal) => {
      finish(
        new Error(
          `server exited before it was ready (code ${code}, signal ${signal})\n${stderr}`,
        ),
      );
    });
  });
}

async function waitForRoot(baseUrl) {
  const deadline = Date.now() + 10_000;
  while (Date.now() < deadline) {
    try {
      const response = await fetch(`${baseUrl}/`);
      if (response.ok) return;
    } catch {
      // Retry until the deadline; startup races are expected.
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  throw new Error(`server did not answer ${baseUrl}/`);
}

function runClick(baseUrl) {
  return new Promise((resolve, reject) => {
    const child = spawn(process.execPath, ['e2e/click.mjs', baseUrl], {
      cwd: fixtureRoot,
      env: process.env,
      stdio: 'inherit',
    });
    child.once('error', reject);
    child.once('exit', (code, signal) => resolve(code ?? (signal ? 1 : 0)));
  });
}

async function stopServer(child) {
  if (!child?.pid || child.exitCode !== null || child.signalCode !== null) {
    return;
  }
  child.kill('SIGTERM');
  await new Promise((resolve) => {
    const timer = setTimeout(resolve, 2000);
    child.once('exit', () => {
      clearTimeout(timer);
      resolve();
    });
  });
  if (child.exitCode === null && child.signalCode === null) {
    child.kill('SIGKILL');
  }
}

async function main() {
  const env = { ...process.env, PORT: '0' };
  delete env.ENGINE_OTLP_ENDPOINT;
  delete env.ENGINE_OTLP_TOKEN;
  const server = spawn(process.execPath, ['server.mjs'], {
    cwd: fixtureRoot,
    env,
    stdio: ['ignore', 'pipe', 'pipe'],
  });
  try {
    const baseUrl = await waitForServerUrl(server);
    await waitForRoot(baseUrl);
    const exitCode = await runClick(baseUrl);
    if (exitCode !== 0) {
      throw new Error(`browser check failed with exit code ${exitCode}`);
    }
  } finally {
    await stopServer(server);
  }
}

try {
  await main();
} catch (error) {
  console.error(error);
  process.exitCode = 1;
}
