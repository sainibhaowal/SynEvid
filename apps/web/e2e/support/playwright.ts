// Phase 9: Playwright Global Setup and Teardown
// Handles daemon lifecycle, authentication, and test environment

import { FullConfig } from '@playwright/test';
import { spawn, ChildProcess } from 'child_process';
import fs from 'fs';
import path from 'path';

let daemonProcess: ChildProcess | null = null;
const DAEMON_PORT = 3333;
const DAEMON_TOKEN = 'playwright-test-token';

export default async function globalSetup(config: FullConfig) {
  console.log('🚀 Starting global test setup...');
  
  // Build the daemon if not already built
  await buildDaemon();
  
  // Start daemon
  await startDaemon();
  
  // Wait for daemon to be healthy
  await waitForDaemonHealth();
  
  // Verify web app is accessible
  await verifyWebApp();
  
  console.log('✅ Global setup complete');
}

export default async function globalTeardown(config: FullConfig) {
  console.log('🛑 Starting global teardown...');
  
  if (daemonProcess) {
    daemonProcess.kill();
    daemonProcess = null;
  }
  
  console.log('✅ Global teardown complete');
}

async function buildDaemon(): Promise<void> {
  console.log('🔨 Building autopsy-daemon...');
  
  return new Promise((resolve, reject) => {
    const proc = spawn('cargo', ['build', '--bin', 'autopsy-daemon', '--release'], {
      stdio: 'inherit',
      cwd: process.cwd(),
    });
    
    proc.on('close', (code) => {
      if (code === 0) {
        console.log('✅ Daemon built successfully');
        resolve();
      } else {
        reject(new Error(`Daemon build failed with code ${code}`));
      }
    });
  });
}

function startDaemon(): Promise<void> {
  return new Promise((resolve, reject) => {
    console.log(`🚀 Starting daemon on port ${DAEMON_PORT}...`);
    
    daemonProcess = spawn('cargo', ['run', '--bin', 'autopsy-daemon', '--release', '--', '--port', DAEMON_PORT.toString()], {
      env: { 
        ...process.env, 
        SYNEVID_LOOPBACK_TOKEN: DAEMON_TOKEN,
        RUST_LOG: 'warn'
      },
      stdio: ['ignore', 'pipe', 'pipe'],
      cwd: process.cwd(),
    });
    
    daemonProcess.stdout?.on('data', (data) => {
      const output = data.toString();
      if (output.includes('Server listening') || output.includes('started')) {
        console.log('✅ Daemon started');
        resolve();
      }
    });
    
    daemonProcess.stderr?.on('data', (data) => {
      console.error(`Daemon stderr: ${data}`);
    });
    
    daemonProcess.on('error', (err) => {
      reject(err);
    });
    
    daemonProcess.on('close', (code) => {
      if (code !== 0 && code !== null) {
        console.error(`Daemon exited with code ${code}`);
      }
    });
    
    // Timeout fallback
    setTimeout(resolve, 10000);
  });
}

async function waitForDaemonHealth(maxRetries = 60): Promise<void> {
  const url = `http://127.0.0.1:${DAEMON_PORT}/api/v1/health`;
  
  for (let i = 0; i < maxRetries; i++) {
    try {
      const response = await fetch(url, {
        headers: { 'Authorization': `Bearer ${DAEMON_TOKEN}` },
      });
      if (response.ok) {
        console.log('✅ Daemon health check passed');
        return;
      }
    } catch {
      // Ignore connection errors
    }
    await new Promise(r => setTimeout(r, 500));
  }
  
  throw new Error('Daemon failed to become healthy');
}

async function verifyWebApp(): Promise<void> {
  const baseURL = process.env.PLAYWRIGHT_BASE_URL || 'http://localhost:3000';
  
  for (let i = 0; i < 30; i++) {
    try {
      const response = await fetch(baseURL);
      if (response.ok) {
        console.log('✅ Web app is accessible');
        return;
      }
    } catch {
      // Ignore
    }
    await new Promise(r => setTimeout(r, 1000));
  }
  
  console.warn('⚠️ Web app may not be fully ready');
}

// Export for use in tests
export { DAEMON_PORT, DAEMON_TOKEN };