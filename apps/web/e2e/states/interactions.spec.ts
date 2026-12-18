// Phase 9: Interaction Tests - real cockpit workflows
//
// Drives the shipped cockpit: workspace rail + Alt+1..8 shortcuts, drawer
// toggle (Ctrl+[), theme persistence, connect/capabilities/manual dialogs,
// report export download, and canvas smoke (only when a daemon graph is
// seeded). The previous version targeted nonexistent routes (/graph,
// /impact) and a fictional scan/baseline wizard.

import { test, expect } from '@playwright/test';

test.describe('User Interactions and Workflows', () => {

  test.beforeEach(async ({ page }) => {
    await page.goto('/', { waitUntil: 'domcontentloaded' });
    await expect(page.locator('h1')).toBeVisible();
    await page.waitForFunction(
      () => document.documentElement.dataset.synevidHydrated === 'true',
      undefined,
      { timeout: 90000 }
    );
  });

  test.describe('Workspace Navigation', () => {
    test('rail buttons switch workspaces and set aria-current', async ({ page }) => {
      await page.getByRole('button', { name: 'Blast Simulator (Alt+3)', exact: true }).click();
      await expect(page.locator('main')).toHaveAttribute('aria-label', 'Blast Simulator');
      await expect(page.getByRole('button', { name: 'Blast Simulator (Alt+3)', exact: true }))
        .toHaveAttribute('aria-current', 'page');
      await expect(page.getByRole('button', { name: 'Code Universe (Alt+2)', exact: true }))
        .not.toHaveAttribute('aria-current', 'page');
    });

    test('Alt+3 keyboard shortcut opens Blast Simulator', async ({ page }) => {
      await page.keyboard.press('Alt+3');
      await expect(page.getByTestId('live-edit-simulator')).toBeVisible();
      await expect(
        page.locator('[aria-live="polite"]').filter({ hasText: 'Workspace changed: Blast Simulator' })
      ).toContainText('Workspace changed: Blast Simulator');
    });

    test('Alt+6 keyboard shortcut opens Gates & Policy', async ({ page }) => {
      await page.keyboard.press('Alt+6');
      await expect(page.locator('h2', { hasText: 'Evaluated Architectural Invariants' })).toBeVisible();
    });

    test('Enter activates a focused rail button', async ({ page }) => {
      await page.getByRole('button', { name: 'Gates & Policy (Alt+6)', exact: true }).focus();
      await page.keyboard.press('Enter');
      await expect(page.locator('main')).toHaveAttribute('aria-label', 'Gates & Policy');
    });
  });

  test.describe('Context Drawer', () => {
    test('toggle button collapses and expands the drawer', async ({ page }) => {
      const toggle = page.getByRole('button', { name: 'Collapse context drawer' });
      await expect(toggle).toHaveAttribute('aria-expanded', 'true');
      await toggle.click();
      await expect(page.getByRole('button', { name: 'Expand context drawer' })).toHaveAttribute('aria-expanded', 'false');
      await expect(page.locator('text=Repository Tree').first()).toBeHidden();
    });

    test('Ctrl+[ toggles the drawer', async ({ page }) => {
      await page.keyboard.press('Control+[');
      await expect(page.getByRole('button', { name: 'Expand context drawer' })).toBeVisible();
      await page.keyboard.press('Control+[');
      await expect(page.locator('text=Repository Tree').first()).toBeVisible();
    });
  });

  test.describe('Dialogs', () => {
    test('Connect dialog opens, labels its path input, Escape closes and restores focus', async ({ page }) => {
      const trigger = page.getByTestId('open-connect-dialog');
      await trigger.focus();
      await trigger.click();
      const dialog = page.locator('[role="dialog"]');
      await expect(dialog).toBeVisible();
      await expect(page.locator('label[for="connect-root-path"]')).toBeVisible();
      await page.keyboard.press('Escape');
      await expect(dialog).toBeHidden();
      await expect(trigger).toBeFocused();
    });

    test('Capabilities dialog closes via its Close button', async ({ page }) => {
      await page.getByTestId('open-capabilities-dialog').click();
      const dialog = page.locator('[role="dialog"]');
      await expect(dialog).toBeVisible();
      await dialog.getByRole('button', { name: 'Close', exact: true }).click();
      await expect(dialog).toBeHidden();
    });

    test('Manual dialog opens with labelled chapter navigation', async ({ page }) => {
      await page.getByRole('button', { name: /Open user manual for/ }).click();
      const dialog = page.locator('[role="dialog"]');
      await expect(dialog).toBeVisible();
      await expect(dialog.locator('nav[aria-label="Manual chapters"]')).toBeVisible();
      await page.keyboard.press('Escape');
      await expect(dialog).toBeHidden();
    });
  });

  test.describe('Theme', () => {
    test('toggle switches dark/light and persists across reload', async ({ page }) => {
      const html = page.locator('html');
      const before = await html.evaluate((el) => el.className);
      await page.getByRole('button', { name: /Switch to .* mode/ }).click();
      await expect(html).not.toHaveClass(before.includes('dark') ? /dark/ : /light/);
      const afterToggle = await html.evaluate((el) => el.className);
      await page.reload({ waitUntil: 'domcontentloaded' });
      await page.waitForFunction(
        () => document.documentElement.dataset.synevidHydrated === 'true',
        undefined,
        { timeout: 90000 }
      );
      await expect(page.locator('html')).toHaveClass(afterToggle.includes('dark') ? /dark/ : /light/);
    });
  });

  test.describe('Drawer Quick Actions', () => {
    test('Export Report downloads a JSON report', async ({ page }) => {
      const downloadPromise = page.waitForEvent('download');
      await page.getByRole('button', { name: /Export Report/ }).click();
      const download = await downloadPromise;
      expect(download.suggestedFilename()).toContain('synevid-report');
      expect(download.suggestedFilename()).toMatch(/\.json$/);
    });

    test('Open Gates & Policy navigates to the gates workspace', async ({ page }) => {
      await page.getByRole('button', { name: /Open Gates & Policy/ }).click();
      await expect(page.locator('main')).toHaveAttribute('aria-label', 'Gates & Policy');
      await expect(page.locator('h2', { hasText: 'Evaluated Architectural Invariants' })).toBeVisible();
    });
  });

  test.describe('Graph Canvas Interactions', () => {
    test('pan and zoom smoke (requires seeded graph)', async ({ page }) => {
      // The WebGL canvas mounts only with a daemon-seeded repository graph.
      let canvasCount = 0;
      for (let i = 0; i < 15; i++) {
        canvasCount = await page.locator('canvas').count();
        if (canvasCount > 0) break;
        await page.waitForTimeout(1000);
      }
      test.skip(canvasCount === 0, 'Graph canvas requires a seeded repository graph (daemon fixture)');
      const canvas = page.locator('canvas').first();
      await canvas.hover();
      await page.mouse.wheel(0, -100);
      await page.mouse.wheel(0, 100);
      await page.mouse.down();
      await page.mouse.move(100, 100);
      await page.mouse.up();
      await expect(canvas).toBeVisible();
    });
  });

  test.describe('Keyboard Navigation', () => {
    test('Tab cycles through interactive elements', async ({ page }) => {
      for (let i = 0; i < 10; i++) {
        await page.keyboard.press('Tab');
        const focused = await page.evaluate(() => document.activeElement?.tagName);
        expect(['BUTTON', 'A', 'INPUT', 'SELECT', 'TEXTAREA']).toContain(focused);
      }
    });

    test('Escape closes dialogs', async ({ page }) => {
      await page.getByTestId('open-capabilities-dialog').click();
      await expect(page.locator('[role="dialog"]')).toBeVisible();
      await page.keyboard.press('Escape');
      await expect(page.locator('[role="dialog"]')).toBeHidden();
    });
  });
});
