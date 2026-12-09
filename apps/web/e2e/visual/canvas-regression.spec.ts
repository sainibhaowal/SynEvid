// Phase 9: Visual Regression Tests - 15 test cases × 16 browser configs
// Pixel-perfect canvas rendering, graph layouts, theme variations

import { test, expect } from '@playwright/test';

const REPOSITORIES = ['minimal', 'rust_lib', 'ts_monorepo', 'cross_client'] as const;
const LAYOUTS = ['force-directed', 'hierarchical', 'circular', 'grid'] as const;
const THEMES = ['light', 'dark', 'high-contrast'] as const;

test.describe('Visual Regression - Canvas Rendering', () => {
  
  test.beforeEach(async ({ page }) => {
    await page.goto('/');
    await page.waitForLoadState('networkidle');
  });

  test.describe('Graph Canvas - Baseline Snapshots', () => {
    for (const repo of REPOSITORIES) {
      test(`graph canvas matches baseline for ${repo}`, async ({ page }) => {
        await page.selectOption('select[name="repository"]', repo);
        await page.click('button:has-text("Scan")');
        await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
        await page.click('button:has-text("Create Baseline")');
        await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
        await page.goto('/graph');
        await page.waitForLoadState('networkidle');
        
        // Wait for canvas to render
        await page.waitForTimeout(1000);
        
        const canvas = page.locator('canvas');
        await expect(canvas).toHaveScreenshot(`graph-${repo}.png`, {
          threshold: 0.1,
          maxDiffPixels: 100,
        });
      });
    }
  });

  test.describe('Graph Canvas - Layout Algorithms', () => {
    for (const layout of LAYOUTS) {
      test(`force-directed layout renders correctly for ${layout}`, async ({ page }) => {
        await page.goto('/graph');
        await page.waitForLoadState('networkidle');
        await page.selectOption('select[name="layout"]', layout);
        await page.waitForTimeout(2000); // Wait for layout to settle
        
        const canvas = page.locator('canvas');
        await expect(canvas).toHaveScreenshot(`graph-layout-${layout}.png`, {
          threshold: 0.15,
          maxDiffPixels: 200,
        });
      });
    }
  });

  test.describe('Graph Canvas - Theme Variations', () => {
    for (const theme of THEMES) {
      test(`graph renders correctly in ${theme} theme`, async ({ page }) => {
        await page.goto('/graph');
        await page.waitForLoadState('networkidle');
        
        if (theme === 'dark') {
          await page.evaluate(() => document.documentElement.classList.add('dark'));
        } else if (theme === 'high-contrast') {
          await page.evaluate(() => {
            document.documentElement.classList.add('dark');
            document.documentElement.style.setProperty('--forced-colors', 'active');
          });
        }
        
        await page.waitForTimeout(500);
        
        const canvas = page.locator('canvas');
        await expect(canvas).toHaveScreenshot(`graph-theme-${theme}.png`, {
          threshold: 0.1,
          maxDiffPixels: 100,
        });
      });
    }
  });

  test.describe('Graph Canvas - Node and Edge Styles', () => {
    test('symbol nodes render with correct shapes by kind', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'rust_lib');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.goto('/graph');
      await page.waitForLoadState('networkidle');
      await page.waitForTimeout(1000);
      
      const canvas = page.locator('canvas');
      await expect(canvas).toHaveScreenshot('graph-node-shapes.png', {
        threshold: 0.1,
        maxDiffPixels: 100,
      });
    });

    test('edge types render with correct styles', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'cross_client');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.goto('/graph');
      await page.waitForLoadState('networkidle');
      await page.waitForTimeout(1000);
      
      const canvas = page.locator('canvas');
      await expect(canvas).toHaveScreenshot('graph-edge-styles.png', {
        threshold: 0.1,
        maxDiffPixels: 100,
      });
    });

    test('highlighted node has distinct visual style', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.goto('/graph');
      await page.waitForLoadState('networkidle');
      await page.fill('input[placeholder="Search symbols..."]', 'main');
      await page.waitForTimeout(500);
      
      const canvas = page.locator('canvas');
      await expect(canvas).toHaveScreenshot('graph-highlighted-node.png', {
        threshold: 0.1,
        maxDiffPixels: 100,
      });
    });

    test('selected node shows details panel', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.goto('/graph');
      await page.waitForLoadState('networkidle');
      await page.waitForTimeout(1000);
      
      const canvas = page.locator('canvas');
      await canvas.click({ position: { x: 300, y: 300 } });
      await expect(page.locator('[data-testid="symbol-details"]')).toBeVisible();
      
      await expect(page.locator('[data-testid="symbol-details"]')).toHaveScreenshot('symbol-details-panel.png', {
        threshold: 0.1,
        maxDiffPixels: 50,
      });
    });
  });

  test.describe('Impact Analysis Canvas', () => {
    test('blast radius visualization matches baseline', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'impact_baseline');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.goto('/impact');
      await page.waitForLoadState('networkidle');
      await page.fill('input[name="symbol-search"]', 'calculateTotal');
      await page.click('button:has-text("Analyze")');
      await page.waitForSelector('[data-testid="blast-radius"]');
      await page.waitForTimeout(1000);
      
      const canvas = page.locator('[data-testid="impact-canvas"]');
      await expect(canvas).toHaveScreenshot('impact-blast-radius.png', {
        threshold: 0.1,
        maxDiffPixels: 100,
      });
    });

    test('impact depth visualization renders correctly', async ({ page }) => {
      await page.goto('/impact');
      await page.waitForLoadState('networkidle');
      await page.fill('input[name="symbol-search"]', 'main');
      await page.click('button:has-text("Analyze")');
      await page.waitForSelector('[data-testid="blast-radius"]');
      await page.waitForTimeout(1000);
      
      const canvas = page.locator('[data-testid="impact-canvas"]');
      await expect(canvas).toHaveScreenshot('impact-depth.png', {
        threshold: 0.15,
        maxDiffPixels: 150,
      });
    });
  });

  test.describe('Dashboard Visual Elements', () => {
    test('dashboard stats cards render correctly', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'rust_lib');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      
      const statsCards = page.locator('[data-testid="stats-cards"]');
      await expect(statsCards).toHaveScreenshot('dashboard-stats.png', {
        threshold: 0.1,
        maxDiffPixels: 50,
      });
    });

    test('verification result card renders correctly', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'verify_invariants_pass');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Verify")');
      await page.waitForSelector('[data-testid="verify-complete"]', { timeout: 30000 });
      
      const resultCard = page.locator('[data-testid="verification-result"]');
      await expect(resultCard).toHaveScreenshot('verification-result-pass.png', {
        threshold: 0.1,
        maxDiffPixels: 50,
      });
    });

    test('verification failure card renders correctly', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'verify_invariants_fail');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Verify")');
      await page.waitForSelector('[data-testid="verify-complete"]', { timeout: 30000 });
      
      const resultCard = page.locator('[data-testid="verification-result"]');
      await expect(resultCard).toHaveScreenshot('verification-result-fail.png', {
        threshold: 0.1,
        maxDiffPixels: 50,
      });
    });
  });

  test.describe('Responsive Design', () => {
    test('desktop layout (1440px)', async ({ page }) => {
      await page.setViewportSize({ width: 1440, height: 900 });
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      
      await expect(page.locator('body')).toHaveScreenshot('layout-desktop.png', {
        threshold: 0.1,
        maxDiffPixels: 200,
      });
    });

    test('tablet layout (768px)', async ({ page }) => {
      await page.setViewportSize({ width: 768, height: 1024 });
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      
      await expect(page.locator('body')).toHaveScreenshot('layout-tablet.png', {
        threshold: 0.15,
        maxDiffPixels: 300,
      });
    });

    test('mobile layout (375px)', async ({ page }) => {
      await page.setViewportSize({ width: 375, height: 667 });
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      
      await expect(page.locator('body')).toHaveScreenshot('layout-mobile.png', {
        threshold: 0.2,
        maxDiffPixels: 500,
      });
    });
  });

  test.describe('Animation and Transition States', () => {
    test('scan progress animation frame', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'rust_lib');
      await page.click('button:has-text("Scan")');
      await page.waitForTimeout(500); // Capture mid-animation
      
      const progressBar = page.locator('[data-testid="scan-progress"]');
      await expect(progressBar).toHaveScreenshot('scan-progress-animation.png', {
        threshold: 0.2,
        maxDiffPixels: 100,
      });
    });

    test('graph layout transition', async ({ page }) => {
      await page.goto('/graph');
      await page.waitForLoadState('networkidle');
      await page.selectOption('select[name="layout"]', 'hierarchical');
      await page.waitForTimeout(100); // Capture mid-transition
      
      const canvas = page.locator('canvas');
      await expect(canvas).toHaveScreenshot('graph-layout-transition.png', {
        threshold: 0.3,
        maxDiffPixels: 500,
      });
    });
  });
});