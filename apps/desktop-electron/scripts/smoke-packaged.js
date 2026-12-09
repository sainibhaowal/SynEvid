'use strict';

// Launch one installed/portable Electron artifact with isolated user data and
// a disposable repository. The application itself performs the authenticated
// daemon, MCP, UI receipt, security, tray, and watchdog checks and writes the
// receipt this harness validates.
const { spawn, spawnSync } = require('node:child_process');
const crypto = require('node:crypto');
const fs = require('node:fs');
const net = require('node:net');
const os = require('node:os');
const path = require('node:path');

const RECEIPT_NAME = '.synevid-smoke-receipt.json';
const QUIT_MARKER_NAME = '.synevid-tray-quit-invoked';
const BLAKE3_PATTERN = /^blake3:[a-f0-9]{64}$/;
const REQUIRED_SECURITY_CHECKS = [
  'context_isolation',
  'node_integration_disabled',
  'sandbox',
  'nonce_csp_verified',
  'untrusted_navigation_blocked',
  'popup_blocked',
  'invalid_ipc_sender_refused',
];

function requireCondition(condition, message) {
  if (!condition) throw new Error(message);
}

function validateSmokeReceipt(receipt, platform = process.platform) {
  requireCondition(receipt && typeof receipt === 'object' && !Array.isArray(receipt), 'Smoke receipt must be an object');
  requireCondition(receipt.schema_version === 1, 'Unsupported packaged smoke receipt schema');
  requireCondition(receipt.status === 'PASS', 'Packaged smoke receipt is not PASS');
  requireCondition(typeof receipt.repository_id === 'string' && receipt.repository_id.length > 0, 'Receipt has no repository identity');
  requireCondition(typeof receipt.snapshot_id === 'string' && receipt.snapshot_id.length > 0, 'Receipt has no snapshot identity');
  requireCondition(Number.isSafeInteger(receipt.files_scanned) && receipt.files_scanned > 0, 'Receipt has no positive scanned-file count');
  requireCondition(BLAKE3_PATTERN.test(receipt.report_digest), 'Receipt report digest is not a BLAKE3 digest');
  requireCondition(Number.isSafeInteger(receipt.runtime_files_verified) && receipt.runtime_files_verified > 0, 'Packaged runtime manifest was not verified');
  requireCondition(receipt.mcp_trajectory_persisted === true, 'MCP trajectory persistence was not verified');
  requireCondition(receipt.ui_receipt_verified === true, 'Visible UI report receipt was not verified');
  requireCondition(receipt.missing_token_status === 401 && receipt.invalid_token_status === 401, 'Daemon rejected-token checks did not return HTTP 401');

  const security = receipt.security_verification;
  requireCondition(security && REQUIRED_SECURITY_CHECKS.every((key) => security[key] === true), 'Packaged Electron security checks are incomplete');

  const controls = receipt.desktop_controls;
  requireCondition(controls?.application_menu_verified === true, 'Native application menu was not verified');
  const trayRequired = platform === 'win32' || platform === 'darwin';
  if (trayRequired) requireCondition(controls?.tray_available === true, `Native tray is required on ${platform}`);
  if (controls?.tray_available) {
    requireCondition(controls.tray_actions_verified === true && controls.tray_quit_action_verified === true, 'Available tray actions were not verified');
  }

  requireCondition(receipt.watchdog_recovery?.state === 'RECOVERED', 'Daemon watchdog did not report recovery');
  requireCondition(receipt.watchdog_recovery.same_repository_restored === true, 'Watchdog recovery did not restore the same repository');
  return true;
}

function createSmokeRepository(root) {
  const repository = path.join(root, 'repository');
  const source = path.join(repository, 'src', 'index.ts');
  fs.mkdirSync(path.dirname(source), { recursive: true });
  fs.writeFileSync(source, [
    'export function calculateTax(amount: number): number {',
    '  return amount * 1.2;',
    '}',
    '',
    'export function checkout(amount: number): number {',
    '  return calculateTax(amount);',
    '}',
    '',
  ].join('\n'), { encoding: 'utf8', flag: 'wx', mode: 0o600 });
  return repository;
}

function reserveLoopbackPort() {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.once('error', reject);
    server.listen(0, '127.0.0.1', () => {
      const address = server.address();
      server.close((error) => error ? reject(error) : resolve(address.port));
    });
  });
}

function appendBounded(current, chunk, maxBytes = 2 * 1024 * 1024) {
  const next = current + chunk.toString();
  return next.length > maxBytes ? next.slice(-maxBytes) : next;
}

function terminateProcessTree(child) {
  if (!child?.pid || child.exitCode !== null || child.signalCode !== null) return;
  if (process.platform === 'win32') {
    spawnSync('taskkill.exe', ['/PID', String(child.pid), '/T', '/F'], {
      encoding: 'utf8',
      timeout: 10_000,
      windowsHide: true,
    });
  } else {
    try { process.kill(-child.pid, 'SIGTERM'); } catch { /* already exited */ }
  }
}

async function waitForAppExit(child, timeoutMs) {
  return new Promise((resolve, reject) => {
    let settled = false;
    let timedOut = false;
    let forceKillTimer;
    const timeoutError = new Error(`Packaged app did not exit within ${timeoutMs} ms`);
    const finish = (error, result) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      clearTimeout(forceKillTimer);
      child.off('error', onError);
      child.off('exit', onExit);
      if (error) reject(error);
      else resolve(result);
    };
    const onError = (error) => finish(error);
    const onExit = (code, signal) => finish(timedOut ? timeoutError : null, { code, signal });
    const timer = setTimeout(() => {
      timedOut = true;
      terminateProcessTree(child);
      forceKillTimer = setTimeout(() => {
        if (process.platform !== 'win32' && child.pid && child.exitCode === null) {
          try { process.kill(-child.pid, 'SIGKILL'); } catch { /* already exited */ }
        }
        finish(timeoutError);
      }, 10_000);
    }, timeoutMs);
    child.once('error', onError);
    child.once('exit', onExit);
  });
}

async function serviceResponds(url) {
  try {
    await fetch(url, { signal: AbortSignal.timeout(750) });
    return true;
  } catch {
    return false;
  }
}

async function waitForSmokeServicesToStop(daemonUrl, cockpitUrl, timeoutMs = 10_000) {
  const deadline = Date.now() + timeoutMs;
  while (Date.now() < deadline) {
    const [daemonRunning, cockpitRunning] = await Promise.all([
      serviceResponds(`${daemonUrl}/api/v1/health`),
      serviceResponds(cockpitUrl),
    ]);
    if (!daemonRunning && !cockpitRunning) return;
    await new Promise((resolve) => setTimeout(resolve, 200));
  }
  throw new Error('Packaged app exited but its daemon or cockpit service is still listening');
}

async function runPackagedSmoke(appPath, { timeoutMs = 240_000 } = {}) {
  requireCondition(typeof appPath === 'string' && fs.existsSync(appPath), `Packaged application does not exist: ${appPath || '(missing path)'}`);
  const absoluteAppPath = path.resolve(appPath);
  const tempRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'synevid-packaged-smoke-'));
  let child;
  try {
    const repository = createSmokeRepository(tempRoot);
    const userData = path.join(tempRoot, 'user-data');
    fs.mkdirSync(userData, { recursive: true });
    const receiptPath = path.join(repository, RECEIPT_NAME);
    const quitMarkerPath = path.join(repository, QUIT_MARKER_NAME);
    requireCondition(!fs.existsSync(receiptPath) && !fs.existsSync(quitMarkerPath), 'Smoke repository unexpectedly contains prior receipt files');

    const daemonPort = await reserveLoopbackPort();
    let cockpitPort = await reserveLoopbackPort();
    while (cockpitPort === daemonPort) cockpitPort = await reserveLoopbackPort();
    const token = crypto.randomBytes(32).toString('hex');
    const cleanEnvironment = { ...process.env };
    delete cleanEnvironment.ELECTRON_RUN_AS_NODE;
    Object.assign(cleanEnvironment, {
      NODE_ENV: 'production',
      SYNEVID_DEV: '0',
      SYNEVID_SMOKE: '1',
      SYNEVID_SMOKE_REPO: repository,
      SYNEVID_PORT: String(daemonPort),
      SYNEVID_LOOPBACK_TOKEN: token,
      COCKPIT_URL: `http://127.0.0.1:${cockpitPort}`,
    });

    child = spawn(absoluteAppPath, ['--user-data-dir', userData], {
      cwd: tempRoot,
      env: cleanEnvironment,
      stdio: ['ignore', 'pipe', 'pipe'],
      detached: process.platform !== 'win32',
      windowsHide: true,
    });
    let stdout = '';
    let stderr = '';
    child.stdout?.on('data', (chunk) => { stdout = appendBounded(stdout, chunk); });
    child.stderr?.on('data', (chunk) => { stderr = appendBounded(stderr, chunk); });

    const exit = await waitForAppExit(child, timeoutMs);
    requireCondition(exit.code === 0, `Packaged app exited unsuccessfully (code=${exit.code}, signal=${exit.signal})\n${stderr.slice(-4000)}\n${stdout.slice(-4000)}`);
    requireCondition(stdout.includes('PACKAGED_SMOKE_PASS'), `Packaged app did not emit its success marker\n${stderr.slice(-4000)}\n${stdout.slice(-4000)}`);
    for (const marker of [
      'PACKAGED_SMOKE_ANALYSIS_PASS',
      'PACKAGED_SMOKE_UI_RECEIPT_PASS',
      'PACKAGED_SMOKE_MCP_PASS',
      'PACKAGED_SECURITY_BOUNDARIES_PASS',
      'PACKAGED_WATCHDOG_RECOVERY_PASS',
      'PACKAGED_MENU_TRAY_PASS',
    ]) {
      requireCondition(stdout.includes(marker), `Packaged app omitted required smoke evidence: ${marker}`);
    }

    requireCondition(fs.existsSync(receiptPath), 'Packaged app did not persist its smoke evidence receipt');
    const receipt = JSON.parse(fs.readFileSync(receiptPath, 'utf8'));
    validateSmokeReceipt(receipt);
    if (receipt.desktop_controls.tray_available) {
      requireCondition(fs.existsSync(quitMarkerPath), 'Tray Quit action did not write the smoke marker');
      requireCondition(stdout.includes('PACKAGED_TRAY_QUIT_ACTION_PASS'), 'Tray Quit action was not exercised');
    }
    await waitForSmokeServicesToStop(`http://127.0.0.1:${daemonPort}`, `http://127.0.0.1:${cockpitPort}`);

    const summary = {
      platform: process.platform,
      repository_id: receipt.repository_id,
      snapshot_id: receipt.snapshot_id,
      files_scanned: receipt.files_scanned,
      report_digest: receipt.report_digest,
      runtime_files_verified: receipt.runtime_files_verified,
      watchdog_recovered: receipt.watchdog_recovery.same_repository_restored,
      clean_shutdown: true,
    };
    console.log('PACKAGED_INSTALL_SMOKE_PASS', JSON.stringify(summary));
    return receipt;
  } finally {
    if (child && child.exitCode === null && child.signalCode === null) terminateProcessTree(child);
    const expectedPrefix = path.join(os.tmpdir(), 'synevid-packaged-smoke-');
    const resolvedTemp = path.resolve(tempRoot);
    requireCondition(resolvedTemp.startsWith(expectedPrefix), 'Refusing to clean a smoke directory outside the dedicated temp prefix');
    fs.rmSync(resolvedTemp, { recursive: true, force: true, maxRetries: 10, retryDelay: 200 });
  }
}

if (require.main === module) {
  runPackagedSmoke(process.argv[2]).catch((error) => {
    console.error('PACKAGED_INSTALL_SMOKE_FAIL', error.stack || error.message);
    process.exitCode = 1;
  });
}

module.exports = { createSmokeRepository, runPackagedSmoke, validateSmokeReceipt };
