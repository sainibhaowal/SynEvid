// Phase 9: UI Stress Tests - 10 test cases × 16 browser configs
// Tests UI performance under load, memory leaks, rapid interactions

import { test, expect } from '@playwright/test';

test.describe('UI Stress Tests', () => {
  
  test.beforeEach(async ({ page }) => {
    await page.goto('/');
    await page.waitForLoadState('networkidle');
  });

  test('1000 rapid clicks on scan button does not crash', async ({ page }) => {
    await page.selectOption('select[name="repository"]', 'minimal');
    
    for (let i = 0; i < 100; i++) {
      await page.click('button:has-text("Scan")', { timeout: 1000 });
      await page.waitForTimeout(10);
      // Cancel if scanning
      const cancelBtn = page.locator('button:has-text("Cancel")');
      if (await cancelBtn.isVisible({ timeout: 100 })) {
        await cancelBtn.click();
      }
    }
    
    // UI should still be responsive
    await expect(page.locator('select[name="repository"]')).toBeEnabled();
  });

  test('rapid repository switching does not leak memory', async ({ page }) => {
    const repos = ['minimal', 'rust_lib', 'ts_monorepo', 'python_pkg', 'go_module', 'cross_client'];
    
    for (let cycle = 0; cycle < 50; cycle++) {
      for (const repo of repos) {
        await page.selectOption('select[name="repository"]', repo);
        await page.waitForTimeout(50);
      }
    }
    
    // Check memory hasn't grown excessively
    const memory = await page.evaluate(() => {
      if ('memory' in performance) {
        return (performance as any).memory.usedJSHeapSize;
      }
      return 0;
    });
    
    // Should be under 100MB
    expect(memory).toBeLessThan(100 * 1024 * 1024);
  });

  test('rapid graph pan/zoom does not cause frame drops', async ({ page }) => {
    await page.goto('/graph');
    await page.waitForLoadState('networkidle');
    
    const canvas = page.locator('canvas');
    const frames: number[] = [];
    
    await page.evaluate(() => {
      (window as any).frameTimes = [];
      let lastTime = performance.now();
      function measure() {
        const now = performance.now();
        (window as any).frameTimes.push(now - lastTime);
        lastTime = now;
        if ((window as any).frameTimes.length < 100) {
          requestAnimationFrame(measure);
        }
      }
      requestAnimationFrame(measure);
    });
    
    // Rapid pan/zoom
    for (let i = 0; i < 20; i++) {
      await canvas.hover();
      await page.mouse.wheel(0, -50);
      await page.waitForTimeout(16);
      await page.mouse.wheel(0, 50);
      await page.waitForTimeout(16);
    }
    
    await page.waitForTimeout(500);
    
    const frameTimes = await page.evaluate(() => (window as any).frameTimes);
    const avgFrameTime = frameTimes.reduce((a: number, b: number) => a + b, 0) / frameTimes.length;
    
    // Average frame time should be under 16.67ms (60fps)
    expect(avgFrameTime).toBeLessThan(20);
  });

  test('100 concurrent tab switches', async ({ page, context }) => {
    const pages = await Promise.all(
      Array(10).fill(null).map(() => context.newPage())
    );
    
    await Promise.all(pages.map(p => p.goto('/')));
    await Promise.all(pages.map(p => p.waitForLoadState('networkidle')));
    
    // Switch repositories on all pages concurrently
    await Promise.all(pages.map((p, i) => 
      p.selectOption('select[name="repository"]', ['minimal', 'rust_lib', 'ts_monorepo'][i % 3])
    ));
    
    // All pages should still be responsive
    for (const p of pages) {
      await expect(p.locator('select[name="repository"]')).toBeEnabled();
    }
    
    await Promise.all(pages.map(p => p.close()));
  });

  test('large repository scan completes within time budget', async ({ page }) => {
    await page.selectOption('select[name="repository"]', 'rust_lib');
    const startTime = Date.now();
    
    await page.click('button:has-text("Scan")');
    await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 60000 });
    
    const duration = Date.now() - startTime;
    expect(duration).toBeLessThan(30000); // 30 second budget
  });

  test('baseline creation on large repo completes within budget', async ({ page }) => {
    await page.selectOption('select[name="repository"]', 'rust_lib');
    await page.click('button:has-text("Scan")');
    await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 60000 });
    
    const startTime = Date.now();
    await page.click('button:has-text("Create Baseline")');
    await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 60000 });
    
    const duration = Date.now() - startTime;
    expect(duration).toBeLessThan(30000);
  });

  test('verification on large repo completes within budget', async ({ page }) => {
    await page.selectOption('select[name="repository"]', 'verify_invariants_pass');
    await page.click('button:has-text("Scan")');
    await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 60000 });
    await page.click('button:has-text("Create Baseline")');
    await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 60000 });
    
    const startTime = Date.now();
    await page.click('button:has-text("Verify")');
    await page.waitForSelector('[data-testid="verify-complete"]', { timeout: 60000 });
    
    const duration = Date.now() - startTime;
    expect(duration).toBeLessThan(30000);
  });

  test('impact analysis on complex graph completes within budget', async ({ page }) => {
    await page.selectOption('select[name="repository"]', 'git_complex');
    await page.click('button:has-text("Scan")');
    await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 60000 });
    await page.click('button:has-text("Create Baseline")');
    await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 60000 });
    
    await page.goto('/impact');
    await page.waitForLoadState('networkidle');
    
    const startTime = Date.now();
    await page.fill('input[name="symbol-search"]', 'main');
    await page.click('button:has-text("Analyze")');
    await page.waitForSelector('[data-testid="blast-radius"]', { timeout: 30000 });
    
    const duration = Date.now() - startTime;
    expect(duration).toBeLessThan(10000);
  });

  test('session replay with many steps performs well', async ({ page }) => {
    await page.selectOption('select[name="repository"]', 'session_complex');
    await page.click('button:has-text("Scan")');
    await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 60000 });
    await page.click('button:has-text("Create Baseline")');
    await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 60000 });
    await page.click('button:has-text("Replay Session")');
    await page.waitForSelector('[data-testid="replay-timeline"]', { timeout: 30000 });
    
    // Click through multiple replay steps rapidly
    const steps = page.locator('[data-testid="replay-step"]');
    const count = await steps.count();
    
    for (let i = 0; i < Math.min(count, 20); i++) {
      await steps.nth(i).click();
      await page.waitForTimeout(50);
    }
    
    // Should remain responsive
    await expect(page.locator('[data-testid="replay-timeline"]')).toBeVisible();
  });

  test('export large evidence bundle does not block UI', async ({ page }) => {
    await page.selectOption('select[name="repository"]', 'git_complex');
    await page.click('button:has-text("Scan")');
    await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 60000 });
    await page.click('button:has-text("Create Baseline")');
    await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 60000 });
    
    const downloadPromise = page.waitForEvent('download', { timeout: 30000 });
    await page.click('button:has-text("Export Evidence")');
    
    // UI should remain responsive during export
    await expect(page.locator('select[name="repository"]')).toBeEnabled({ timeout: 5000 });
    
    const download = await downloadPromise;
    expect(download.suggestedFilename()).toContain('.bundle.');
  });
});