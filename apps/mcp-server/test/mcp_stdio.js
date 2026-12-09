// Minimal MCP stdio client for protocol-level end-to-end tests (roadmap §6:
// "exercises it through the MCP server, not just the CLI").
//
// The MCP stdio transport is newline-delimited JSON-RPC 2.0 — one JSON object per
// line, no Content-Length headers. This client speaks exactly that and spawns the
// real `dist/index.js` server, the same process an agent host starts, so the tests
// assert the wire protocol rather than calling tool handlers in-process.

import { spawn } from 'node:child_process';
import net from 'node:net';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { randomUUID } from 'node:crypto';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
export const SERVER_ENTRY = path.resolve(HERE, '..', 'dist', 'index.js');
export const WORKSPACE_ROOT = path.resolve(HERE, '..', '..', '..');
export const REPO_API_ROOT = path.join(WORKSPACE_ROOT, 'benchmarks', 'corpus', 'repo-api');

/**
 * Pins the spawned server to the workspace build when present: the resolver
 * otherwise prefers a possibly stale `~/.cargo/bin` install, which would
 * validate old behavior instead of the code under test.
 */
function pinnedBinary() {
  const isWin = process.platform === 'win32';
  const exe = isWin ? 'autopsy.exe' : 'autopsy';
  for (const cand of [
    path.join(WORKSPACE_ROOT, 'target', 'debug', exe),
    path.join(WORKSPACE_ROOT, 'target', 'release', exe),
  ]) {
    if (fs.existsSync(cand)) return cand;
  }
  return null;
}

function pinnedDaemonBinary() {
  const isWin = process.platform === 'win32';
  const exe = isWin ? 'synevid-ui.exe' : 'synevid-ui';
  for (const cand of [
    path.join(WORKSPACE_ROOT, 'target', 'debug', exe),
    path.join(WORKSPACE_ROOT, 'target', 'release', exe),
  ]) {
    if (fs.existsSync(cand)) return cand;
  }
  return null;
}

/** A throwaway copy of the corpus fixture, so receipts never touch committed ground truth. */
export function freshWorkspaceCopy(prefix) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), prefix));
  // Never copy the engine's analysis store: tests run commands against the
  // corpus concurrently, so `.autopsy/` is being written while we copy — and a
  // copied store (session counter included) would poison determinism anyway.
  fs.cpSync(REPO_API_ROOT, dir, {
    recursive: true,
    filter: (src) => path.basename(src) !== '.autopsy',
  });
  return dir;
}

/**
 * Spawns the MCP server and completes the protocol handshake.
 * Returns `{request, notify, stderr, close}`.
 *
 * `entry` overrides the server file to spawn — used by the release-artifact
 * test to run `dist/index.bundle.js`, the exact file users install.
 */
async function reserveLoopbackPort() {
  return new Promise((resolve, reject) => {
    const socket = net.createServer();
    socket.once('error', reject);
    socket.listen(0, '127.0.0.1', () => {
      const address = socket.address();
      if (!address || typeof address === 'string') {
        socket.close();
        reject(new Error('Could not allocate a local test port'));
        return;
      }
      socket.close((error) => error ? reject(error) : resolve(address.port));
    });
  });
}

async function startTestDaemon(cwd) {
  // Use pinnedDaemonBinary to find the synevid-ui binary in either debug or release
  const binary = pinnedDaemonBinary();
  if (!binary) {
    throw new Error(`Current-source daemon binary (synevid-ui) missing in target/debug/ or target/release/; build with cargo build -p synevid-ui`);
  }
  const port = await reserveLoopbackPort();
  const token = randomUUID();
  const child = spawn(binary, ['--host', '127.0.0.1', '--port', String(port), '--repo-root', cwd], {
    cwd: WORKSPACE_ROOT,
    env: { ...process.env, SYNEVID_LOOPBACK_TOKEN: token },
    stdio: ['ignore', 'pipe', 'pipe'],
    windowsHide: true,
  });
  let logs = '';
  child.stdout.setEncoding('utf8');
  child.stderr.setEncoding('utf8');
  child.stdout.on('data', (chunk) => { logs += chunk; });
  child.stderr.on('data', (chunk) => { logs += chunk; });

  const deadline = Date.now() + 20_000;
  while (Date.now() < deadline) {
    if (child.exitCode !== null) {
      throw new Error(`Test daemon exited with ${child.exitCode}: ${logs}`);
    }
    try {
      const response = await fetch(`http://127.0.0.1:${port}/api/v1/health`, {
        headers: { Authorization: `Bearer ${token}` },
        signal: AbortSignal.timeout(500),
      });
      if (response.ok) {
        return { child, port, token, logs: () => logs };
      }
    } catch {
      // Startup is asynchronous; retry only until the bounded readiness deadline.
    }
    await new Promise((resolve) => setTimeout(resolve, 100));
  }
  child.kill();
  throw new Error(`Timed out waiting for test daemon health: ${logs}`);
}

function stopProcess(child) {
  if (!child || child.exitCode !== null) return Promise.resolve();
  return new Promise((resolve) => {
    const timer = setTimeout(() => {
      if (child.exitCode === null) child.kill('SIGKILL');
      resolve();
    }, 3_000);
    child.once('exit', () => {
      clearTimeout(timer);
      resolve();
    });
    child.kill();
  });
}

export async function startMcpServer({ entry = SERVER_ENTRY, cwd = REPO_API_ROOT, daemon = false } = {}) {
  const binary = pinnedBinary();
  const env = { ...process.env, RUST_BACKTRACE: '0' };
  if (binary) env.AUTOPSY_BIN = binary;
  let testDaemon;
  if (daemon) {
    testDaemon = await startTestDaemon(cwd);
    env.SYNEVID_DAEMON_HOST = '127.0.0.1';
    env.SYNEVID_DAEMON_PORT = String(testDaemon.port);
    env.SYNEVID_DAEMON_URL = `http://127.0.0.1:${testDaemon.port}`;
    env.SYNEVID_LOOPBACK_TOKEN = testDaemon.token;
  }

  const child = spawn(process.execPath, [entry], {
    cwd,
    env,
    stdio: ['pipe', 'pipe', 'pipe'],
  });

  let stderr = '';
  child.stderr.setEncoding('utf8');
  child.stderr.on('data', (chunk) => {
    stderr += chunk;
  });

  let buffer = '';
  let exited = false;
  const pending = new Map();
  let nextId = 1;

  child.on('exit', (code) => {
    exited = true;
    for (const { reject } of pending.values()) {
      reject(new Error(`MCP server exited with code ${code}: ${stderr}`));
    }
    pending.clear();
  });

  child.stdout.setEncoding('utf8');
  child.stdout.on('data', (chunk) => {
    buffer += chunk;
    for (;;) {
      const newline = buffer.indexOf('\n');
      if (newline < 0) break;
      const line = buffer.slice(0, newline).trim();
      buffer = buffer.slice(newline + 1);
      if (!line) continue;
      let message;
      try {
        message = JSON.parse(line);
      } catch {
        continue; // not a JSON-RPC frame; the server logs only to stderr anyway
      }
      if (message.id !== undefined && pending.has(message.id)) {
        const { resolve, reject } = pending.get(message.id);
        pending.delete(message.id);
        if (message.error) {
          reject(new Error(`MCP error response: ${JSON.stringify(message.error)}`));
        } else {
          resolve(message.result);
        }
      }
    }
  });

  function send(message) {
    child.stdin.write(`${JSON.stringify(message)}\n`);
  }

  function request(method, params = {}) {
    const id = nextId++;
    return new Promise((resolve, reject) => {
      pending.set(id, { resolve, reject });
      send({ jsonrpc: '2.0', id, method, params });
    });
  }

  function notify(method, params = {}) {
    send({ jsonrpc: '2.0', method, params });
  }

  await request('initialize', {
    protocolVersion: '2025-06-18',
    capabilities: {},
    clientInfo: { name: 'synevid-e2e', version: '1.0.0' },
  });
  notify('notifications/initialized');

  return {
    request,
    notify,
    get stderr() {
      return stderr;
    },
    async close() {
      if (!exited) {
        child.stdin.end();
        await stopProcess(child);
      }
      if (testDaemon) await stopProcess(testDaemon.child);
    },
  };
}

/**
 * Calls one MCP tool and decodes its answer.
 * Every Synevid tool returns one text content block holding the evidence
 * envelope; `envelope` is that parsed JSON (null when the block is not JSON).
 */
export async function callTool(client, name, args = {}) {
  const result = await client.request('tools/call', { name, arguments: args });
  const text = result?.content?.[0]?.text ?? '';
  let envelope = null;
  try {
    envelope = JSON.parse(text);
  } catch {
    // leave envelope null; callers assert on it for well-formed answers
  }
  return { result, text, envelope, isError: result?.isError === true };
}
