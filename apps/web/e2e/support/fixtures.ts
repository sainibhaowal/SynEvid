// Phase 9: Playwright Test Fixtures and Utilities
// Shared test infrastructure for all E2E tests

import { test as base, type Page, type BrowserContext } from '@playwright/test';
import { spawn, ChildProcess } from 'child_process';
import fs from 'fs';
import path from 'path';

interface DaemonInfo {
  url: string;
  token: string;
  process: ChildProcess;
}

interface EvidenceCollector {
  collect(): Promise<void>;
  flush(): Promise<void>;
}

// Extend Playwright test with custom fixtures
type TestFixtures = {
  daemon: DaemonInfo;
  pageWithState: Page;
  evidenceCollector: EvidenceCollector;
  testRepo: string;
};

export const test = base.extend<TestFixtures>({
  // Spawn real daemon for each test
  daemon: async ({}, use) => {
    const token = 'test-token-' + Math.random().toString(36).substring(7);
    const port = 3333; // Use fixed port for tests
    
    const proc = spawn('cargo', ['run', '--bin', 'autopsy-daemon', '--', '--port', port.toString()], {
      env: { 
        ...process.env, 
        SYNEVID_LOOPBACK_TOKEN: token,
        RUST_LOG: 'info'
      },
      stdio: ['ignore', 'pipe', 'pipe'],
    });
    
    const url = `http://127.0.0.1:${port}`;
    
    // Wait for daemon to be healthy
    await waitForHealth(url, token);
    
    await use({ url, token, process: proc });
    
    // Cleanup
    proc.kill();
  },

  // Page with initialized state
  pageWithState: async ({ page, daemon }, use) => {
    await page.goto('/');
    await page.waitForLoadState('networkidle');
    
    // Inject test helpers
    await page.addInitScript(() => {
      window.__TEST_SET_STATE__ = (state: string) => {
        (window as any).__TEST_STATE__ = state;
      };
      window.__TEST_GET_STATE__ = () => (window as any).__TEST_STATE__;
    });
    
    await use(page);
  },

  // Evidence collector for test artifacts
  evidenceCollector: async ({ page }, use) => {
    const collector = new EvidenceCollectorImpl(page);
    await use(collector);
    await collector.flush();
  },

  // Test repository fixture
  testRepo: async ({}, use) => {
    await use('minimal');
  },
});

async function waitForHealth(url: string, token: string, maxRetries = 60): Promise<void> {
  for (let i = 0; i < maxRetries; i++) {
    try {
      const response = await fetch(`${url}/api/v1/health`, {
        headers: { 'Authorization': `Bearer ${token}` },
      });
      if (response.ok) {
        return;
      }
    } catch {
      // Ignore connection errors during startup
    }
    await new Promise(r => setTimeout(r, 500));
  }
  throw new Error(`Daemon at ${url} failed to become healthy`);
}

class EvidenceCollectorImpl implements EvidenceCollector {
  private artifacts: Map<string, Buffer> = new Map();
  
  constructor(private page: Page) {}
  
  async collect(): Promise<void> {
    const testName = this.page.url().split('/').pop() || 'unknown';
    const timestamp = new Date().toISOString().replace(/[:.]/g, '-');
    const dir = `test-results/evidence/${testName}-${timestamp}`;
    
    await fs.promises.mkdir(dir, { recursive: true });
    
    // Screenshot
    const screenshot = await this.page.screenshot({ fullPage: true });
    await fs.promises.writeFile(`${dir}/screenshot.png`, screenshot);
    this.artifacts.set('screenshot', screenshot);
    
    // Trace (if enabled)
    // await this.page.context().tracing.stop({ path: `${dir}/trace.zip` });
    
    // Console logs
    const logs = await this.page.evaluate(() => (window as any).__CONSOLE_LOGS__ || []);
    await fs.promises.writeFile(`${dir}/console.log`, JSON.stringify(logs, null, 2));
    
    // Network requests
    const network = await this.page.evaluate(() => (window as any).__NETWORK_LOGS__ || []);
    await fs.promises.writeFile(`${dir}/network.log`, JSON.stringify(network, null, 2));
    
    // Daemon logs (would be collected from daemon process)
    // await fs.promises.writeFile(`${dir}/daemon.log`, daemonLogs);
  }
  
  async flush(): Promise<void> {
    // Evidence is written during collect()
  }
}

// Helper functions for tests
export async function selectRepository(page: Page, repoName: string): Promise<void> {
  await page.selectOption('select[name="repository"]', repoName);
  await page.waitForTimeout(100); // Allow state to update
}

export async function runScan(page: Page): Promise<void> {
  await page.click('button:has-text("Scan")');
  await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 60000 });
}

export async function runBaseline(page: Page): Promise<void> {
  await page.click('button:has-text("Create Baseline")');
  await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 60000 });
}

export async function runVerify(page: Page): Promise<void> {
  await page.click('button:has-text("Verify")');
  await page.waitForSelector('[data-testid="verify-complete"]', { timeout: 60000 });
}

export async function runImpactAnalysis(page: Page, symbol: string): Promise<void> {
  await page.goto('/impact');
  await page.waitForLoadState('networkidle');
  await page.fill('input[name="symbol-search"]', symbol);
  await page.click('button:has-text("Analyze")');
  await page.waitForSelector('[data-testid="blast-radius"]', { timeout: 30000 });
}

export async function startSession(page: Page): Promise<void> {
  await page.click('button:has-text("Start Session")');
  await page.waitForSelector('[data-testid="session-active"]', { timeout: 10000 });
}

export async function replaySession(page: Page): Promise<void> {
  await page.click('button:has-text("Replay Session")');
  await page.waitForSelector('[data-testid="replay-timeline"]', { timeout: 30000 });
}

export async function exportEvidence(page: Page, format: 'json' | 'sarif' | 'bundle' = 'bundle'): Promise<string> {
  const downloadPromise = page.waitForEvent('download');
  await page.click(`button:has-text("Export ${format.toUpperCase()}")`);
  const download = await downloadPromise;
  return download.suggestedFilename();
}

// Test data generators
export function generateTestSymbol(kind: 'function' | 'class' | 'module' = 'function'): string {
  const names = ['calculate', 'process', 'validate', 'transform', 'analyze', 'compute'];
  const suffix = Math.random().toString(36).substring(2, 8);
  return `${names[Math.floor(Math.random() * names.length)]}${suffix}`;
}

export const TEST_REPOSITORIES = [
  'minimal',
  'rust_lib',
  'ts_monorepo',
  'python_pkg',
  'go_module',
  'git_complex',
  'cross_client',
  'impact_baseline',
  'impact_add_function',
  'impact_delete_function',
  'impact_change_signature',
  'impact_add_import',
  'verify_invariants_pass',
  'verify_invariants_fail',
  'verify_partial',
  'verify_unknown',
  'session_basic',
  'session_complex',
  'session_replay',
] as const;

export type TestRepository = typeof TEST_REPOSITORIES[number];

// Assertion helpers
export async function expectVerdict(page: Page, expected: 'PASS' | 'FAIL' | 'PARTIAL' | 'UNKNOWN'): Promise<void> {
  const verdict = page.locator('[data-testid="verdict"]');
  await expect(verdict).toContainText(expected);
}

export async function expectCoverage(page: Page, expected: 'Verified' | 'Partial' | 'Unknown'): Promise<void> {
  const coverage = page.locator('[data-testid="coverage-state"]');
  await expect(coverage).toContainText(expected);
}

export async function expectDigestMatch(page: Page, expectedDigest: string): Promise<void> {
  const digest = page.locator('[data-testid="receipt-digest"]');
  await expect(digest).toContainText(expectedDigest);
}