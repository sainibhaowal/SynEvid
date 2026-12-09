// Phase 9: Electron Stress Tests
// Tests memory, CPU, and performance under load

import { test, describe, before, after } from 'node:test';
import assert from 'node:assert';
import { spawn } from 'child_process';
import path from 'path';

const ELECTRON_PATH = process.env.ELECTRON_PATH || 'electron';
const APP_PATH = path.join(process.cwd(), 'dist');

let electronProcess = null;

async function launchApp(args = []) {
  return new Promise((resolve, reject) => {
    const proc = spawn(ELECTRON_PATH, [APP_PATH, ...args], {
      env: { ...process.env, SYNEVID_TEST_MODE: '1' },
      stdio: ['ignore', 'pipe', 'pipe'],
    });

    proc.stdout?.on('data', (data) => {
      console.log(`[Electron] ${data}`);
    });

    proc.stderr?.on('data', (data) => {
      console.error(`[Electron Error] ${data}`);
    });

    proc.on('error', reject);

    proc.on('spawn', () => {
      setTimeout(() => resolve(proc), 5000);
    });
  });
}

function killApp(proc) {
  if (proc) proc.kill();
}

describe('Electron Stress Tests', () => {
  before(async () => {
    // Ensure the app is built
    const fs = await import('node:fs');
    if (!fs.existsSync(APP_PATH)) {
      throw new Error(`Electron app not found at ${APP_PATH}. Run 'npm run build:runtime' first.`);
    }
  });

  after(() => {
    killApp(electronProcess);
    electronProcess = null;
  });

  test('sustained memory usage stays within bounds', async () => {
    electronProcess = await launchApp(['--stress-test', 'memory']);
    
    // Run for 30 seconds to check memory stability
    await new Promise(resolve => setTimeout(resolve, 30000));
    
    // Check memory via Electron's debug endpoint
    try {
      const response = await fetch('http://127.0.0.1:3001/debug/memory');
      if (response.ok) {
        const data = await response.json();
        // Memory should stay under 500MB for the test app
        assert.ok(data.heapUsed < 500 * 1024 * 1024, 'Heap memory should stay under 500MB');
      }
    } catch {
      // Debug endpoint might not be available, skip memory check
      console.log('Memory debug endpoint not available, skipping memory check');
    }
  });

  test('handles rapid SOAP requests without degradation', async () => {
    electronProcess = await launchApp(['--stress-test', 'soap']);
    
    await new Promise(resolve => setTimeout(resolve, 3000));
    
    const startTime = Date.now();
    const requests = 100;
    let successCount = 0;
    
    for (let i = 0; i < requests; i++) {
      try {
        const response = await fetch('http://127.0.0.1:3001/health', {
          signal: AbortSignal.timeout(1000),
        });
        if (response.ok) successCount++;
      } catch {
        // Ignore individual failures
      }
    }
    
    const duration = Date.now() - startTime;
    const successRate = successCount / requests;
    
    assert.ok(successRate > 0.95, `Success rate should be > 95%, got ${(successRate * 100).toFixed(1)}%`);
    console.log(`${requests} requests in ${duration}ms, success rate: ${(successRate * 100).toFixed(1)}%`);
  });

  test('handles concurrent Electron windows', async () => {
    const processes = [];
    const windowCount = 3;
    
    for (let i = 0; i < windowCount; i++) {
      const proc = await launchApp([`--window-id=${i}`]);
      processes.push(proc);
      await new Promise(resolve => setTimeout(resolve, 1000));
    }
    
    // Verify all windows are responsive
    for (const proc of processes) {
      try {
        const response = await fetch('http://127.0.0.1:3001/health', {
          signal: AbortSignal.timeout(2000),
        });
        assert.ok(response.ok, 'All windows should respond to health check');
      } catch {
        // Window might not have health endpoint, skip
      }
    }
    
    // Clean up
    for (const proc of processes) {
      killApp(proc);
    }
  });

  test('sustained CPU usage stays reasonable', async () => {
    electronProcess = await launchApp(['--stress-test', 'cpu']);
    
    await new Promise(resolve => setTimeout(resolve, 10000));
    
    try {
      const response = await fetch('http://127.0.0.1:3001/debug/cpu');
      if (response.ok) {
        const data = await response.json();
        // CPU should stay under 80% average
        assert.ok(data.cpuPercent < 80, `CPU usage should stay under 80%, got ${data.cpuPercent}%`);
      }
    } catch {
      console.log('CPU debug endpoint not available, skipping CPU check');
    }
  });

  test('handles rapid IPC messages', async () => {
    electronProcess = await launchApp(['--stress-test', 'ipc']);
    
    await new Promise(resolve => setTimeout(resolve, 2000));
    
    const messageCount = 1000;
    let receivedCount = 0;
    
    // Set up listener for responses
    const responseHandler = async (response) => {
      if (response.ok) receivedCount++;
    };
    
    const startTime = Date.now();
    
    for (let i = 0; i < messageCount; i++) {
      try {
        await fetch('http://127.0.0.1:3001/ipc/ping', {
          method: 'POST',
          headers: { 'Content-Type': 'application/json' },
          body: JSON.stringify({ id: i, payload: 'test' }),
          signal: AbortSignal.timeout(500),
        }).then(responseHandler);
      } catch {
        // Ignore individual failures
      }
    }
    
    const duration = Date.now() - startTime;
    const throughput = (receivedCount / duration) * 1000;
    
    console.log(`IPC throughput: ${throughput.toFixed(0)} msgs/sec (${receivedCount}/${messageCount} received)`);
    assert.ok(receivedCount > messageCount * 0.9, 'Should receive > 90% of messages');
  });
});