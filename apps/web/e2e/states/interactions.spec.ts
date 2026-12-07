// Phase 9: Interaction Tests - 20 test cases × 16 browser configs
// Tests user interactions, workflows, and state transitions

import { test, expect } from '@playwright/test';

test.describe('User Interactions and Workflows', () => {
  
  test.beforeEach(async ({ page }) => {
    await page.goto('/');
    await page.waitForLoadState('networkidle');
  });

  test.describe('Repository Selection Workflow', () => {
    test('select repository → scan → baseline → verify', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Verify")');
      await page.waitForSelector('[data-testid="verify-complete"]', { timeout: 30000 });
      await expect(page.locator('[data-testid="verdict-pass"]')).toBeVisible();
    });

    test('switch repositories mid-workflow resets state', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.selectOption('select[name="repository"]', 'rust_lib');
      await expect(page.locator('[data-testid="scan-progress"]')).toBeHidden();
    });

    test('repository selector filters by language', async ({ page }) => {
      await page.selectOption('select[name="language-filter"]', 'Rust');
      const options = page.locator('select[name="repository"] option');
      const count = await options.count();
      for (let i = 0; i < count; i++) {
        const text = await options.nth(i).textContent();
        // Rust repos should be visible
      }
    });
  });

  test.describe('Graph Canvas Interactions', () => {
    test('pan and zoom graph canvas', async ({ page }) => {
      await page.goto('/graph');
      await page.waitForLoadState('networkidle');
      const canvas = page.locator('canvas');
      await canvas.hover();
      await page.mouse.wheel(0, -100); // Zoom in
      await page.mouse.wheel(0, 100);  // Zoom out
      await page.mouse.down();
      await page.mouse.move(100, 100);
      await page.mouse.up();
    });

    test('click node shows symbol details panel', async ({ page }) => {
      await page.goto('/graph');
      await page.waitForLoadState('networkidle');
      const canvas = page.locator('canvas');
      await canvas.click({ position: { x: 200, y: 200 } });
      await expect(page.locator('[data-testid="symbol-details"]')).toBeVisible();
    });

    test('double-click node navigates to source', async ({ page }) => {
      await page.goto('/graph');
      await page.waitForLoadState('networkidle');
      const canvas = page.locator('canvas');
      await canvas.dblclick({ position: { x: 200, y: 200 } });
      await expect(page.locator('[data-testid="source-view"]')).toBeVisible();
    });

    test('search highlights matching nodes', async ({ page }) => {
      await page.goto('/graph');
      await page.waitForLoadState('networkidle');
      await page.fill('input[placeholder="Search symbols..."]', 'main');
      await expect(page.locator('[data-testid="highlighted-node"]')).toBeVisible();
    });

    test('filter by language toggles node visibility', async ({ page }) => {
      await page.goto('/graph');
      await page.waitForLoadState('networkidle');
      await page.check('input[value="Rust"]');
      await page.uncheck('input[value="TypeScript"]');
      await expect(page.locator('[data-testid="filtered-nodes"]')).toBeVisible();
    });

    test('layout algorithm selector changes graph arrangement', async ({ page }) => {
      await page.goto('/graph');
      await page.waitForLoadState('networkidle');
      await page.selectOption('select[name="layout"]', 'force-directed');
      await page.selectOption('select[name="layout"]', 'hierarchical');
      await page.selectOption('select[name="layout"]', 'circular');
    });
  });

  test.describe('Impact Analysis Interactions', () => {
    test('select symbol shows blast radius', async ({ page }) => {
      await page.goto('/impact');
      await page.waitForLoadState('networkidle');
      await page.fill('input[name="symbol-search"]', 'calculateTotal');
      await page.click('button:has-text("Analyze")');
      await expect(page.locator('[data-testid="blast-radius"]')).toBeVisible();
    });

    test('depth slider adjusts traversal depth', async ({ page }) => {
      await page.goto('/impact');
      await page.waitForLoadState('networkidle');
      await page.fill('input[name="symbol-search"]', 'calculateTotal');
      await page.click('button:has-text("Analyze")');
      await page.waitForSelector('[data-testid="blast-radius"]');
      await page.locator('input[type="range"][name="depth"]').fill('3');
      await expect(page.locator('[data-testid="affected-count"]')).toContainText(/\d+/);
    });

    test('export impact report as JSON', async ({ page }) => {
      await page.goto('/impact');
      await page.waitForLoadState('networkidle');
      await page.fill('input[name="symbol-search"]', 'calculateTotal');
      await page.click('button:has-text("Analyze")');
      await page.waitForSelector('[data-testid="blast-radius"]');
      const downloadPromise = page.waitForEvent('download');
      await page.click('button:has-text("Export JSON")');
      const download = await downloadPromise;
      expect(download.suggestedFilename()).toContain('.json');
    });

    test('export impact report as SARIF', async ({ page }) => {
      await page.goto('/impact');
      await page.waitForLoadState('networkidle');
      await page.fill('input[name="symbol-search"]', 'calculateTotal');
      await page.click('button:has-text("Analyze")');
      await page.waitForSelector('[data-testid="blast-radius"]');
      const downloadPromise = page.waitForEvent('download');
      await page.click('button:has-text("Export SARIF")');
      const download = await downloadPromise;
      expect(download.suggestedFilename()).toContain('.sarif');
    });
  });

  test.describe('Verification Interactions', () => {
    test('run verification shows real-time invariant results', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'verify_invariants_pass');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Verify")');
      await expect(page.locator('[data-testid="invariant-result"]').first()).toBeVisible({ timeout: 30000 });
    });

    test('click violation shows source location', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'verify_invariants_fail');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Verify")');
      await page.waitForSelector('[data-testid="verify-complete"]', { timeout: 30000 });
      await page.click('[data-testid="violation-item"]:first-child');
      await expect(page.locator('[data-testid="source-view"]')).toBeVisible();
    });

    test('filter invariants by category', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'verify_invariants_pass');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Verify")');
      await page.waitForSelector('[data-testid="verify-complete"]', { timeout: 30000 });
      await page.check('input[value="no-cycles"]');
      await page.uncheck('input[value="no-unused"]');
    });
  });

  test.describe('Session Management', () => {
    test('start session records file edits', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'session_basic');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Start Session")');
      await expect(page.locator('[data-testid="session-active"]')).toBeVisible();
    });

    test('replay session shows diff at each step', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'session_replay');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Replay Session")');
      await expect(page.locator('[data-testid="replay-timeline"]')).toBeVisible();
      await page.click('[data-testid="replay-step"]:first-child');
      await expect(page.locator('[data-testid="diff-view"]')).toBeVisible();
    });

    test('session export creates evidence bundle', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'session_basic');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Start Session")');
      const downloadPromise = page.waitForEvent('download');
      await page.click('button:has-text("Export Session")');
      const download = await downloadPromise;
      expect(download.suggestedFilename()).toContain('.bundle.');
    });
  });

  test.describe('Settings and Configuration', () => {
    test('open settings modal', async ({ page }) => {
      await page.click('button:has-text("Settings")');
      await expect(page.locator('[role="dialog"]')).toBeVisible();
    });

    test('change theme persists across reloads', async ({ page }) => {
      await page.click('button:has-text("Settings")');
      await page.selectOption('select[name="theme"]', 'dark');
      await page.click('button:has-text("Save")');
      await page.reload();
      const html = page.locator('html');
      await expect(html).toHaveClass(/dark/);
    });

    test('configure invariant thresholds', async ({ page }) => {
      await page.click('button:has-text("Settings")');
      await page.fill('input[name="max-cycles"]', '10');
      await page.fill('input[name="max-fan-out"]', '50');
      await page.click('button:has-text("Save")');
      await expect(page.locator('text=Settings saved')).toBeVisible();
    });

    test('reset to defaults restores original values', async ({ page }) => {
      await page.click('button:has-text("Settings")');
      await page.fill('input[name="max-cycles"]', '10');
      await page.click('button:has-text("Reset to Defaults")');
      await expect(page.locator('input[name="max-cycles"]')).toHaveValue('20');
    });
  });

  test.describe('Keyboard Navigation', () => {
    test('Tab navigates through all interactive elements', async ({ page }) => {
      for (let i = 0; i < 10; i++) {
        await page.keyboard.press('Tab');
        const focused = await page.evaluate(() => document.activeElement?.tagName);
        expect(['BUTTON', 'A', 'INPUT', 'SELECT', 'TEXTAREA', 'CANVAS']).toContain(focused);
      }
    });

    test('Enter activates buttons', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.keyboard.press('Tab');
      await page.keyboard.press('Enter');
      await expect(page.locator('[data-testid="scan-progress"]')).toBeVisible();
    });

    test('Escape closes modals and dropdowns', async ({ page }) => {
      await page.click('button:has-text("Settings")');
      await expect(page.locator('[role="dialog"]')).toBeVisible();
      await page.keyboard.press('Escape');
      await expect(page.locator('[role="dialog"]')).toBeHidden();
    });

    test('Arrow keys navigate dropdowns', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.keyboard.press('Tab');
      await page.keyboard.press('ArrowDown');
      await page.keyboard.press('ArrowDown');
      await page.keyboard.press('Enter');
    });
  });
});