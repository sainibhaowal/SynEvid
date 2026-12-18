// Phase 9: UI State Tests - cockpit shell states
//
// Drives the shipped single-page cockpit (src/app/page.tsx). The previous
// version asserted a fictional wizard UI (scan/baseline buttons, fake
// data-testids, seeded repository states) that never existed in the app.
// States here are the real shell states: initializing (hydrated), ready,
// no-repository (empty canvas), per-workspace panels, verdict/coverage
// badges, and daemon-absent error resilience. Daemon-backed graph data is
// only asserted when present (canvas), never fabricated.

import { test, expect } from '@playwright/test';

const WORKSPACES = [
  { name: 'Repositories (Alt+1)', label: 'Repositories' },
  { name: 'Code Universe (Alt+2)', label: 'Code Universe' },
  { name: 'Blast Simulator (Alt+3)', label: 'Blast Simulator' },
  { name: 'Git Galaxy (Alt+4)', label: 'Git Galaxy' },
  { name: 'Trajectory & Jobs (Alt+5)', label: 'Trajectory & Jobs' },
  { name: 'Gates & Policy (Alt+6)', label: 'Gates & Policy' },
  { name: 'AI MCP Cockpit (Alt+7)', label: 'AI MCP Cockpit' },
  { name: 'Settings & Plugins (Alt+8)', label: 'Settings & Plugins' },
] as const;

test.describe('UI States - Cockpit Shell', () => {

  test.beforeEach(async ({ page }) => {
    await page.goto('/', { waitUntil: 'domcontentloaded' });
    await expect(page.locator('h1')).toBeVisible();
    await page.waitForFunction(
      () => document.documentElement.dataset.synevidHydrated === 'true',
      undefined,
      { timeout: 90000 }
    );
  });

  test.describe('State: Initializing', () => {
    test('shows brand and version after hydration', async ({ page }) => {
      await expect(page.locator('h1', { hasText: 'SYNEVID' })).toBeVisible();
      await expect(page.locator('header')).toContainText('v0.6.0');
    });

    test('primary navigation marks Code Universe current', async ({ page }) => {
      const current = page.getByRole('button', { name: 'Code Universe (Alt+2)', exact: true });
      await expect(current).toHaveAttribute('aria-current', 'page');
      await expect(page.locator('main')).toHaveAttribute('aria-label', 'Code Universe');
    });
  });

  test.describe('State: Ready (shell interactive)', () => {
    test('shows landmarks and repository selector', async ({ page }) => {
      await expect(page.locator('nav[aria-label="Primary workspaces"]')).toBeVisible();
      await expect(page.getByLabel('Active repository')).toBeAttached();
      await expect(page.getByRole('button', { name: /Connect/ }).first()).toBeEnabled();
    });

    test('canvas area shows graph or empty state', async ({ page }) => {
      // With a seeded daemon graph the WebGL canvas mounts; without one the
      // cockpit shows the connect-a-repository empty state. Exactly one of
      // these is the real initial state in either environment.
      const initial = page.locator('canvas, h2:has-text("Connect a repository to explore its graph"), h2:has-text("Canvas loading independently")');
      await expect(initial.first()).toBeVisible();
    });

    test('shows coverage and snapshot chrome', async ({ page }) => {
      await expect(page.locator('header')).toContainText(/COVERAGE:/);
      await expect(page.locator('footer')).toContainText(/Snapshot:/);
    });
  });

  test.describe('State: Refreshing', () => {
    test('refresh announces completion to live region', async ({ page }) => {
      await page.getByTestId('refresh-button').click();
      await expect(
        page.locator('[aria-live="polite"]').filter({ hasText: 'Snapshot telemetry refreshed' })
      ).toContainText('Snapshot telemetry refreshed');
    });
  });

  test.describe('State: Repositories workspace', () => {
    test('shows overview invariants table with scoped headers', async ({ page }) => {
      await page.getByRole('button', { name: 'Repositories (Alt+1)', exact: true }).click();
      await expect(page.locator('main')).toHaveAttribute('aria-label', 'Repositories');
      const table = page.locator('table').first();
      await expect(table).toBeVisible();
      await expect(table.locator('th[scope="col"]').first()).toBeVisible();
    });
  });

  test.describe('State: Verification (Gates & Policy)', () => {
    test('shows invariant evaluation panel and filters', async ({ page }) => {
      await page.getByRole('button', { name: 'Gates & Policy (Alt+6)', exact: true }).click();
      await expect(page.locator('h2', { hasText: 'Evaluated Architectural Invariants' })).toBeVisible();
      await expect(page.getByRole('button', { name: /All \(\d+\)/ })).toBeVisible();
    });

    test('header verdict badge reflects invariant outcome', async ({ page }) => {
      // PASS when no failing rules are loaded, FAIL otherwise; one must show.
      const verdict = page.locator('header').getByText(/^(PASS|FAIL)$/);
      await expect(verdict.first()).toBeVisible();
    });
  });

  test.describe('State: Impact Analysis (Blast Simulator)', () => {
    test('shows simulator with select-file prompt when no file chosen', async ({ page }) => {
      await page.getByRole('button', { name: 'Blast Simulator (Alt+3)', exact: true }).click();
      await expect(page.getByTestId('live-edit-simulator')).toBeVisible();
      await expect(page.locator('text=Select a source file from the repository tree')).toBeVisible();
    });
  });

  test.describe('State: Sessions (Trajectory & Jobs)', () => {
    test('shows forensic timeline panel', async ({ page }) => {
      await page.getByRole('button', { name: 'Trajectory & Jobs (Alt+5)', exact: true }).click();
      await expect(page.locator('h2', { hasText: 'Real-Time Forensic Timeline' })).toBeVisible();
    });
  });

  test.describe('State: AI Cockpit and Settings workspaces', () => {
    test('AI workspace shows working-history panel', async ({ page }) => {
      await page.getByRole('button', { name: 'AI MCP Cockpit (Alt+7)', exact: true }).click();
      await expect(page.locator('h2', { hasText: 'Persistent Working History' })).toBeVisible();
    });

    test('settings workspace shows system configuration', async ({ page }) => {
      await page.getByRole('button', { name: 'Settings & Plugins (Alt+8)', exact: true }).click();
      await expect(page.locator('h2', { hasText: 'System Configuration' })).toBeVisible();
    });

    test('git workspace shows time-travel panel', async ({ page }) => {
      await page.getByRole('button', { name: 'Git Galaxy (Alt+4)', exact: true }).click();
      await expect(page.locator('h2', { hasText: 'Git Time-Travel Galaxy' })).toBeVisible();
    });
  });

  test.describe('State: Daemon absent (error resilience)', () => {
    test('shell stays navigable when no graph data is available', async ({ page }) => {
      // Locally there is no daemon on :3333, so the canvas area must show an
      // explanatory state while navigation remains fully functional. With a
      // seeded daemon the canvas itself is the state; either way switching
      // workspaces must work.
      const canvas = page.locator('canvas');
      const emptyState = page.locator('h2:has-text("Connect a repository"), h2:has-text("Repository analysis unavailable")');
      await expect(canvas.or(emptyState).first()).toBeVisible();
      await page.getByRole('button', { name: 'Gates & Policy (Alt+6)', exact: true }).click();
      await expect(page.locator('h2', { hasText: 'Evaluated Architectural Invariants' })).toBeVisible();
    });
  });

  test.describe('State: all workspaces reachable from rail', () => {
    for (const ws of WORKSPACES) {
      test(`switches to ${ws.label}`, async ({ page }) => {
        await page.getByRole('button', { name: ws.name, exact: true }).click();
        await expect(page.locator('main')).toHaveAttribute('aria-label', ws.label);
        await expect(page.getByRole('button', { name: ws.name, exact: true })).toHaveAttribute('aria-current', 'page');
      });
    }
  });
});
