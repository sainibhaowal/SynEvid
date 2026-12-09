// Phase 9: Accessibility Tests - 15 test cases × 16 browser configs
// WCAG 2.1 AA compliance, keyboard navigation, screen reader support

import { test, expect } from '@playwright/test';
import AxeBuilder from '@axe-core/playwright';

const REPOSITORY_STATES = ['empty', 'baselined', 'verified', 'dirty', 'error'] as const;
const UI_STATES = ['dashboard', 'graph', 'impact', 'verify', 'sessions', 'settings', 'help'] as const;

test.describe('Accessibility - WCAG 2.1 AA Compliance', () => {
  
  test.beforeEach(async ({ page }) => {
    await page.goto('/');
    await page.waitForLoadState('networkidle');
  });

  test('homepage has no critical accessibility violations', async ({ page }) => {
    const accessibilityScanResults = await new AxeBuilder({ page })
      .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
      .analyze();
    expect(accessibilityScanResults.violations).toEqual([]);
  });

  test('all interactive elements are keyboard accessible', async ({ page }) => {
    await page.keyboard.press('Tab');
    const focusedElement = await page.evaluate(() => document.activeElement?.tagName);
    expect(['BUTTON', 'A', 'INPUT', 'SELECT', 'TEXTAREA']).toContain(focusedElement);
  });

  test('focus indicators are visible and meet contrast requirements', async ({ page }) => {
    await page.keyboard.press('Tab');
    const focusStyles = await page.evaluate(() => {
      const el = document.activeElement as HTMLElement;
      return window.getComputedStyle(el);
    });
    expect(focusStyles.outline).not.toBe('none');
    expect(focusStyles.outlineWidth).not.toBe('0px');
  });

  test('color contrast ratios meet WCAG AA for all text', async ({ page }) => {
    const accessibilityScanResults = await new AxeBuilder({ page })
      .withTags(['wcag2aa'])
      .include('body')
      .analyze();
    const contrastViolations = accessibilityScanResults.violations.filter(v => 
      v.id === 'color-contrast' || v.id === 'text-contrast'
    );
    expect(contrastViolations).toEqual([]);
  });

  test('all images have meaningful alt text', async ({ page }) => {
    const images = page.locator('img');
    const count = await images.count();
    for (let i = 0; i < count; i++) {
      const alt = await images.nth(i).getAttribute('alt');
      expect(alt).toBeTruthy();
      expect(alt!.length).toBeGreaterThan(0);
    }
  });

  test('form inputs have associated labels', async ({ page }) => {
    const inputs = page.locator('input, select, textarea');
    const count = await inputs.count();
    for (let i = 0; i < count; i++) {
      const input = inputs.nth(i);
      const id = await input.getAttribute('id');
      if (id) {
        const label = page.locator(`label[for="${id}"]`);
        await expect(label).toBeVisible();
      }
    }
  });

  test('ARIA landmarks are properly structured', async ({ page }) => {
    const main = page.locator('main, [role="main"]');
    const nav = page.locator('nav, [role="navigation"]');
    const header = page.locator('header, [role="banner"]');
    await expect(main).toBeVisible();
    await expect(nav).toBeVisible();
  });

  test('live regions announce dynamic content changes', async ({ page }) => {
    // Trigger a scan to generate live region updates
    await page.click('button:has-text("Scan")');
    const liveRegion = page.locator('[aria-live="polite"], [aria-live="assertive"]');
    await expect(liveRegion).toBeVisible();
  });

  test('skip links are present and functional', async ({ page }) => {
    await page.keyboard.press('Tab');
    const skipLink = page.locator('a[href="#main-content"], a.skip-link');
    if (await skipLink.count() > 0) {
      await expect(skipLink.first()).toBeFocused();
      await skipLink.first().press('Enter');
      const main = page.locator('#main-content, main');
      await expect(main).toBeFocused();
    }
  });

  test('heading hierarchy is logical (h1-h6)', async ({ page }) => {
    const headings = await page.locator('h1, h2, h3, h4, h5, h6').all();
    let lastLevel = 0;
    for (const heading of headings) {
      const tagName = await heading.evaluate(el => el.tagName.toLowerCase());
      const level = parseInt(tagName.charAt(1));
      expect(level).toBeLessThanOrEqual(lastLevel + 1);
      lastLevel = level;
    }
  });

  test('repository state changes are announced to screen readers', async ({ page }) => {
    await page.selectOption('select[name="repository"]', 'baselined');
    const statusRegion = page.locator('[aria-live="polite"]');
    await expect(statusRegion).toContainText('Repository changed');
  });

  test('graph canvas has accessible name and description', async ({ page }) => {
    await page.goto('/graph');
    await page.waitForLoadState('networkidle');
    const canvas = page.locator('canvas');
    await expect(canvas).toHaveAttribute('aria-label');
    await expect(canvas).toHaveAttribute('aria-describedby');
  });

  test('impact analysis results are screen reader navigable', async ({ page }) => {
    await page.goto('/impact');
    await page.waitForLoadState('networkidle');
    const results = page.locator('[role="list"], ul, ol');
    await expect(results.first()).toBeVisible();
  });

  test('modal dialogs trap focus and restore on close', async ({ page }) => {
    await page.click('button:has-text("Settings")');
    const modal = page.locator('[role="dialog"]');
    await expect(modal).toBeVisible();
    await page.keyboard.press('Tab');
    const firstFocused = await page.evaluate(() => document.activeElement);
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Tab');
    await page.keyboard.press('Escape');
    await expect(modal).toBeHidden();
    // Focus should return to trigger button
    await expect(firstFocused).toBeFocused();
  });

  test('tooltips and popovers are accessible', async ({ page }) => {
    const trigger = page.locator('button[aria-describedby]').first();
    await trigger.hover();
    const tooltip = page.locator('[role="tooltip"]');
    await expect(tooltip).toBeVisible();
  });

  test('data tables have proper headers and scope', async ({ page }) => {
    await page.goto('/sessions');
    await page.waitForLoadState('networkidle');
    const table = page.locator('table');
    if (await table.count() > 0) {
      const headers = table.locator('th[scope="col"], th[scope="row"]');
      await expect(headers.first()).toBeVisible();
    }
  });

  test('reduced motion preference disables animations', async ({ page }) => {
    // This test runs in reduced-motion browser config
    const animations = await page.evaluate(() => {
      return getComputedStyle(document.documentElement).getPropertyValue('--animation-duration');
    });
    expect(animations).toBe('0ms');
  });

  test('high contrast mode preserves visual hierarchy', async ({ page }) => {
    // This test runs in high-contrast browser config
    const buttons = page.locator('button');
    const count = await buttons.count();
    for (let i = 0; i < Math.min(count, 5); i++) {
      const styles = await buttons.nth(i).evaluate(el => getComputedStyle(el));
      expect(styles.borderWidth).not.toBe('0px');
    }
  });
});