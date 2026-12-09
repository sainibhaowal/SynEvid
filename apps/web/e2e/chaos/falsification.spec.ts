// Phase 9: Chaos & Falsification Tests - 20 test cases × 16 browser configs
// Tests system behavior under adverse conditions

import { test, expect } from '@playwright/test';

test.describe('Chaos & Falsification Tests', () => {
  
  test.beforeEach(async ({ page }) => {
    await page.goto('/');
    await page.waitForLoadState('networkidle');
  });

  test.describe('Database Corruption Scenarios', () => {
    test('corrupted SQLite WAL file detected and reported', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      
      // Simulate WAL corruption via test API
      await page.request.post('/api/test/corrupt-sqlite', {
        data: { type: 'wal', repository: 'minimal' },
      });
      
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="error-state"]', { timeout: 10000 });
      await expect(page.locator('[data-testid="error-message"]')).toContainText('database');
    });

    test('truncated git pack file handled gracefully', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'git_complex');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      
      await page.request.post('/api/test/corrupt-git', {
        data: { type: 'truncate-pack', repository: 'git_complex' },
      });
      
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="error-state"]', { timeout: 10000 });
      await expect(page.locator('[data-testid="error-message"]')).toContainText('git');
    });

    test('deleted referenced git objects detected', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'git_complex');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      
      await page.request.post('/api/test/corrupt-git', {
        data: { type: 'delete-objects', repository: 'git_complex' },
      });
      
      await page.click('button:has-text("Verify")');
      await page.waitForSelector('[data-testid="verify-complete"]', { timeout: 30000 });
      await expect(page.locator('[data-testid="verdict-fail"]')).toBeVisible();
      await expect(page.locator('[data-testid="violations-list"]')).toContainText('missing object');
    });
  });

  test.describe('Daemon Failure Scenarios', () => {
    test('daemon killed during scan recovers on restart', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'rust_lib');
      await page.click('button:has-text("Scan")');
      await page.waitForTimeout(1000); // Let scan start
      
      // Kill daemon via test API
      await page.request.post('/api/test/kill-daemon');
      
      // Should show connection lost
      await expect(page.locator('[data-testid="connection-status"]')).toContainText('Disconnected');
      
      // Restart daemon
      await page.request.post('/api/test/restart-daemon');
      
      // Should reconnect and resume or allow retry
      await expect(page.locator('[data-testid="connection-status"]')).toContainText('Connected', { timeout: 15000 });
      await expect(page.locator('button:has-text("Retry")')).toBeVisible();
    });

    test('client disconnect during replay preserves state', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'session_replay');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Replay Session")');
      await page.waitForSelector('[data-testid="replay-timeline"]', { timeout: 30000 });
      
      // Simulate disconnect
      await page.evaluate(() => {
        if ((window as any).replayWs) {
          (window as any).replayWs.close();
        }
      });
      
      // Click a replay step
      await page.click('[data-testid="replay-step"]:first-child');
      
      // Should show offline indicator but preserve local state
      await expect(page.locator('[data-testid="offline-indicator"]')).toBeVisible();
      await expect(page.locator('[data-testid="replay-timeline"]')).toBeVisible();
    });

    test('expired auth token triggers re-auth flow', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      
      // Expire token via test API
      await page.request.post('/api/test/expire-token');
      
      await page.click('button:has-text("Create Baseline")');
      
      // Should show re-auth prompt
      await expect(page.locator('[data-testid="auth-expired-modal"]')).toBeVisible();
      await page.click('button:has-text("Re-authenticate")');
      
      // Should complete operation after re-auth
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
    });
  });

  test.describe('Concurrent Modification Scenarios', () => {
    test('file changes during scan handled consistently', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      
      // Modify file via test API during scan
      await page.waitForTimeout(500);
      await page.request.post('/api/test/modify-file', {
        data: { repository: 'minimal', file: 'src/lib.rs', content: 'fn new_function() {}' },
      });
      
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      
      // Scan should complete (may show warning about changes)
      await expect(page.locator('[data-testid="scan-complete"]')).toBeVisible();
    });

    test('dynamic imports analyzed with partial coverage', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'verify_unknown');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Verify")');
      await page.waitForSelector('[data-testid="verify-complete"]', { timeout: 30000 });
      
      await expect(page.locator('[data-testid="verdict-partial"]')).toBeVisible();
      await expect(page.locator('[data-testid="unknown-items"]')).toContainText('eval');
      await expect(page.locator('[data-testid="unknown-items"]')).toContainText('dynamic import');
    });

    test('eval and generated code marked as unknown', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'verify_unknown');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      
      await page.goto('/graph');
      await page.waitForLoadState('networkidle');
      
      // Find nodes with unknown coverage
      const unknownNodes = page.locator('[data-testid="coverage-unknown"]');
      await expect(unknownNodes.first()).toBeVisible();
    });
  });

  test.describe('Resource Exhaustion Scenarios', () => {
    test('memory budget exceeded triggers graceful degradation', async ({ page }) => {
      // Set low memory budget via test API
      await page.request.post('/api/test/set-budget', {
        data: { memory_mb: 10 },
      });
      
      await page.selectOption('select[name="repository"]', 'rust_lib');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      
      // Should complete but may use streaming/chunked processing
      await expect(page.locator('[data-testid="scan-complete"]')).toBeVisible();
      await expect(page.locator('[data-testid="budget-warning"]')).toBeVisible();
    });

    test('CPU budget exceeded shows throttling indicator', async ({ page }) => {
      await page.request.post('/api/test/set-budget', {
        data: { cpu_percent: 10 },
      });
      
      await page.goto('/graph');
      await page.waitForLoadState('networkidle');
      
      // Trigger layout computation
      await page.selectOption('select[name="layout"]', 'force-directed');
      
      await expect(page.locator('[data-testid="throttling-indicator"]')).toBeVisible();
    });

    test('file size limit skips oversized files', async ({ page }) => {
      await page.request.post('/api/test/set-budget', {
        data: { max_file_bytes: 100 },
      });
      
      await page.selectOption('select[name="repository"]', 'rust_lib');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      
      await expect(page.locator('[data-testid="skipped-files"]')).toBeVisible();
      await expect(page.locator('[data-testid="skipped-count"]')).toContainText(/\d+/);
    });
  });

  test.describe('Filesystem Edge Cases', () => {
    test('read-only repository degrades gracefully', async ({ page }) => {
      await page.request.post('/api/test/set-readonly', {
        data: { repository: 'minimal', readonly: true },
      });
      
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="error-state"]', { timeout: 10000 });
      await expect(page.locator('[data-testid="error-message"]')).toContainText('read-only');
    });

    test('symlink outside repo root blocked', async ({ page }) => {
      await page.request.post('/api/test/create-symlink', {
        data: { repository: 'minimal', target: '/etc/passwd', link: 'src/evil.rs' },
      });
      
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      
      // Symlink should be ignored or blocked
      await expect(page.locator('[data-testid="security-warning"]')).toBeVisible();
    });

    test('path traversal attempts blocked', async ({ page }) => {
      await page.request.post('/api/test/create-path-traversal', {
        data: { repository: 'minimal', path: '../../../../etc/passwd' },
      });
      
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      
      await expect(page.locator('[data-testid="security-warning"]')).toContainText('path traversal');
    });

    test('uncommitted changes detected in dirty worktree', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'git_complex');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      
      // Make uncommitted change
      await page.request.post('/api/test/modify-file', {
        data: { repository: 'git_complex', file: 'src/main.rs', content: 'fn main() { println!("modified"); }' },
      });
      
      await page.click('button:has-text("Verify")');
      await page.waitForSelector('[data-testid="verify-complete"]', { timeout: 30000 });
      
      await expect(page.locator('[data-testid="dirty-worktree-warning"]')).toBeVisible();
    });
  });

  test.describe('Network Partition Scenarios', () => {
    test('partial network failure during multi-repo operation', async ({ page, context }) => {
      const pages = await Promise.all(
        Array(3).fill(null).map(() => context.newPage())
      );
      
      await Promise.all(pages.map(p => p.goto('/')));
      await Promise.all(pages.map(p => p.waitForLoadState('networkidle')));
      
      const repos = ['minimal', 'rust_lib', 'ts_monorepo'];
      await Promise.all(pages.map((p, i) => p.selectOption('select[name="repository"]', repos[i])));
      await Promise.all(pages.map(p => p.click('button:has-text("Scan")')));
      
      // Simulate network partition for one client
      await pages[1].evaluate(() => {
        (window as any).simulateNetworkPartition = true;
      });
      
      await Promise.all(pages.map(p => p.waitForSelector('[data-testid="scan-complete"]', { timeout: 60000 })));
      
      // Two should succeed, one may show error
      let successCount = 0;
      for (const p of pages) {
        if (await p.locator('[data-testid="scan-complete"]').isVisible()) {
          successCount++;
        }
      }
      expect(successCount).toBeGreaterThanOrEqual(2);
      
      await Promise.all(pages.map(p => p.close()));
    });

    test('DNS resolution failure handled gracefully', async ({ page }) => {
      await page.route('**/api/**', route => route.abort('dns'));
      
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      
      await expect(page.locator('[data-testid="network-error"]')).toBeVisible({ timeout: 10000 });
      await expect(page.locator('[data-testid="retry-button"]')).toBeVisible();
      
      await page.unroute('**/api/**');
      await page.click('[data-testid="retry-button"]');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
    });
  });
});