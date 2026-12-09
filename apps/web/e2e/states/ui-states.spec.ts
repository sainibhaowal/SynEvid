// Phase 9: UI State Tests - 14 states × 16 browser configs
// Tests all application states and transitions

import { test, expect } from '@playwright/test';

const APP_STATES = [
  'initializing',
  'ready',
  'no-repository',
  'repository-selected',
  'scanning',
  'baselining',
  'baselined',
  'verifying',
  'verified-pass',
  'verified-fail',
  'verified-partial',
  'impact-analysis',
  'session-active',
  'error'
] as const;

const REPOSITORY_TYPES = ['minimal', 'rust_lib', 'ts_monorepo', 'python_pkg', 'go_module', 'cross_client'] as const;

test.describe('UI States - 14 Application States', () => {
  
  test.beforeEach(async ({ page }) => {
    await page.goto('/');
    await page.waitForLoadState('networkidle');
  });

  test.describe('State: Initializing', () => {
    test('shows loading spinner during initialization', async ({ page }) => {
      await page.reload();
      const spinner = page.locator('[data-testid="initializing-spinner"], .spinner');
      await expect(spinner).toBeVisible();
    });

    test('displays version and build info', async ({ page }) => {
      await page.reload();
      const version = page.locator('[data-testid="version-info"]');
      await expect(version).toContainText('v0.');
    });
  });

  test.describe('State: Ready (No Repository)', () => {
    test('shows empty state with repository selector', async ({ page }) => {
      await expect(page.locator('[data-testid="empty-state"]')).toBeVisible();
      await expect(page.locator('select[name="repository"]')).toBeVisible();
    });

    test('displays welcome message and quick start guide', async ({ page }) => {
      await expect(page.locator('text=Welcome to SynEvid')).toBeVisible();
      await expect(page.locator('text=Select a repository')).toBeVisible();
    });

    test('shows recent repositories list', async ({ page }) => {
      const recentList = page.locator('[data-testid="recent-repos"]');
      await expect(recentList).toBeVisible();
    });
  });

  test.describe('State: Repository Selected', () => {
    for (const repoType of REPOSITORY_TYPES) {
      test(`loads ${repoType} repository metadata`, async ({ page }) => {
        await page.selectOption('select[name="repository"]', repoType);
        await expect(page.locator('[data-testid="repo-info"]')).toBeVisible();
        await expect(page.locator('text=' + repoType)).toBeVisible();
      });
    }

    test('enables scan button after repository selection', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'minimal');
      await expect(page.locator('button:has-text("Scan")')).toBeEnabled();
    });

    test('shows repository stats (files, symbols, languages)', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'rust_lib');
      await expect(page.locator('[data-testid="file-count"]')).toBeVisible();
      await expect(page.locator('[data-testid="symbol-count"]')).toBeVisible();
      await expect(page.locator('[data-testid="language-list"]')).toBeVisible();
    });
  });

  test.describe('State: Scanning', () => {
    test('shows progress indicator during scan', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await expect(page.locator('[data-testid="scan-progress"]')).toBeVisible();
    });

    test('displays real-time file processing count', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'rust_lib');
      await page.click('button:has-text("Scan")');
      await expect(page.locator('[data-testid="files-processed"]')).toBeVisible();
    });

    test('shows current file being processed', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'rust_lib');
      await page.click('button:has-text("Scan")');
      await expect(page.locator('[data-testid="current-file"]')).toBeVisible();
    });

    test('cancel button stops scan and returns to ready', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'rust_lib');
      await page.click('button:has-text("Scan")');
      await page.click('button:has-text("Cancel")');
      await expect(page.locator('[data-testid="empty-state"]')).toBeVisible({ timeout: 5000 });
    });
  });

  test.describe('State: Baselining', () => {
    test('shows baseline progress with symbol count', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await expect(page.locator('[data-testid="baseline-progress"]')).toBeVisible();
    });

    test('displays graph construction steps', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await expect(page.locator('text=Building dependency graph')).toBeVisible();
    });
  });

  test.describe('State: Baselined', () => {
    test('shows baseline summary with digest', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await expect(page.locator('[data-testid="baseline-digest"]')).toBeVisible();
    });

    test('enables verify and impact buttons', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await expect(page.locator('button:has-text("Verify")')).toBeEnabled();
      await expect(page.locator('button:has-text("Impact Analysis")')).toBeEnabled();
    });

    test('shows symbol and edge counts in graph', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await expect(page.locator('[data-testid="symbol-count"]')).toContainText(/\d+/);
      await expect(page.locator('[data-testid="edge-count"]')).toContainText(/\d+/);
    });
  });

  test.describe('State: Verifying', () => {
    test('shows verification progress with invariant list', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'minimal');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Verify")');
      await expect(page.locator('[data-testid="verify-progress"]')).toBeVisible();
      await expect(page.locator('[data-testid="invariant-list"]')).toBeVisible();
    });

    test('displays real-time invariant check results', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'verify_invariants_pass');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Verify")');
      await expect(page.locator('[data-testid="invariant-result"]')).toBeVisible();
    });
  });

  test.describe('State: Verified Pass', () => {
    test('shows green checkmark and PASS verdict', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'verify_invariants_pass');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Verify")');
      await page.waitForSelector('[data-testid="verify-complete"]', { timeout: 30000 });
      await expect(page.locator('[data-testid="verdict-pass"]')).toBeVisible();
      await expect(page.locator('text=PASS')).toBeVisible();
    });

    test('displays coverage percentage', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'verify_invariants_pass');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Verify")');
      await page.waitForSelector('[data-testid="verify-complete"]', { timeout: 30000 });
      await expect(page.locator('[data-testid="coverage-percent"]')).toContainText('%');
    });

    test('shows evidence receipt with BLAKE3 digest', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'verify_invariants_pass');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Verify")');
      await page.waitForSelector('[data-testid="verify-complete"]', { timeout: 30000 });
      await expect(page.locator('[data-testid="receipt-digest"]')).toBeVisible();
    });
  });

  test.describe('State: Verified Fail', () => {
    test('shows red X and FAIL verdict with violations', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'verify_invariants_fail');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Verify")');
      await page.waitForSelector('[data-testid="verify-complete"]', { timeout: 30000 });
      await expect(page.locator('[data-testid="verdict-fail"]')).toBeVisible();
      await expect(page.locator('text=FAIL')).toBeVisible();
      await expect(page.locator('[data-testid="violations-list"]')).toBeVisible();
    });

    test('shows specific invariant violations with locations', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'verify_invariants_fail');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Verify")');
      await page.waitForSelector('[data-testid="verify-complete"]', { timeout: 30000 });
      const violations = page.locator('[data-testid="violation-item"]');
      await expect(violations.first()).toBeVisible();
    });
  });

  test.describe('State: Verified Partial', () => {
    test('shows warning icon and PARTIAL verdict', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'verify_partial');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Verify")');
      await page.waitForSelector('[data-testid="verify-complete"]', { timeout: 30000 });
      await expect(page.locator('[data-testid="verdict-partial"]')).toBeVisible();
      await expect(page.locator('text=PARTIAL')).toBeVisible();
    });

    test('lists unknown and partial coverage items', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'verify_partial');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Verify")');
      await page.waitForSelector('[data-testid="verify-complete"]', { timeout: 30000 });
      await expect(page.locator('[data-testid="unknown-items"]')).toBeVisible();
      await expect(page.locator('[data-testid="partial-items"]')).toBeVisible();
    });
  });

  test.describe('State: Impact Analysis', () => {
    test('shows blast radius visualization', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'impact_baseline');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Impact Analysis")');
      await expect(page.locator('[data-testid="impact-canvas"]')).toBeVisible();
    });

    test('displays affected symbols count', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'impact_baseline');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Impact Analysis")');
      await expect(page.locator('[data-testid="affected-count"]')).toContainText(/\d+/);
    });

    test('shows impact depth and breadth metrics', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'impact_baseline');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Impact Analysis")');
      await expect(page.locator('[data-testid="impact-depth"]')).toBeVisible();
      await expect(page.locator('[data-testid="impact-breadth"]')).toBeVisible();
    });
  });

  test.describe('State: Session Active', () => {
    test('shows session timeline with edits', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'session_basic');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Start Session")');
      await expect(page.locator('[data-testid="session-timeline"]')).toBeVisible();
    });

    test('displays real-time file changes', async ({ page }) => {
      await page.selectOption('select[name="repository"]', 'session_basic');
      await page.click('button:has-text("Scan")');
      await page.waitForSelector('[data-testid="scan-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Create Baseline")');
      await page.waitForSelector('[data-testid="baseline-complete"]', { timeout: 30000 });
      await page.click('button:has-text("Start Session")');
      await expect(page.locator('[data-testid="file-changes"]')).toBeVisible();
    });
  });

  test.describe('State: Error', () => {
    test('shows error message with recovery actions', async ({ page }) => {
      // Simulate error by selecting non-existent repo
      await page.evaluate(() => {
        localStorage.setItem('synevid-test-error', 'true');
      });
      await page.reload();
      await expect(page.locator('[data-testid="error-state"]')).toBeVisible();
      await expect(page.locator('button:has-text("Retry")')).toBeVisible();
      await expect(page.locator('button:has-text("Report Issue")')).toBeVisible();
    });

    test('displays error code and technical details', async ({ page }) => {
      await page.evaluate(() => {
        localStorage.setItem('synevid-test-error', 'true');
      });
      await page.reload();
      await expect(page.locator('[data-testid="error-code"]')).toBeVisible();
      await expect(page.locator('[data-testid="error-details"]')).toBeVisible();
    });
  });
});