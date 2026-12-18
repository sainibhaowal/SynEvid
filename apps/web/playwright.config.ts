// Phase 9: Playwright Test Configuration - Production Grade
// 4 browsers x 4 modes = 16 browser configurations + 4 specialized projects
// (stress, chaos, soap, a11y). Matrix projects ignore the specialized spec
// directories so e.g. a11y specs run once under the `a11y` project instead of
// being duplicated across all 16 matrix projects on a full run.

import { defineConfig, devices } from '@playwright/test';

// Specialized spec dirs run only under their dedicated projects below.
const SPECIALIZED_IGNORE = ['**/a11y/**', '**/soap/**', '**/stress/**', '**/chaos/**'];

const BROWSERS = [
  { base: 'chromium', device: 'Desktop Chrome' },
  { base: 'firefox', device: 'Desktop Firefox' },
  { base: 'webkit', device: 'Desktop Safari' },
  { base: 'chromium-headless-shell', device: 'Desktop Chrome', channel: 'chromium-headless-shell' },
] as const;

const MODES = [
  { suffix: '', extra: {} },
  { suffix: '-reduced-motion', extra: { reducedMotion: 'reduce' as const } },
  { suffix: '-high-contrast', extra: { colorScheme: 'dark' as const, forcedColors: 'active' as const } },
  {
    suffix: '-reduced-motion-high-contrast',
    extra: { reducedMotion: 'reduce' as const, colorScheme: 'dark' as const, forcedColors: 'active' as const },
  },
] as const;

const matrixProjects = MODES.flatMap((mode) =>
  BROWSERS.map((browser) => ({
    name: `${browser.base}${mode.suffix}`,
    testIgnore: SPECIALIZED_IGNORE,
    use: {
      ...devices[browser.device],
      ...('channel' in browser ? { channel: browser.channel } : {}),
      ...mode.extra,
    },
  }))
);

export default defineConfig({
  testDir: './e2e',
  fullyParallel: true,
  forbidOnly: !!process.env.CI,
  retries: process.env.CI ? 2 : 1,
  workers: process.env.CI ? 4 : undefined,
  reporter: [
    ['line'],
    ['html', { outputFolder: 'playwright-report', open: 'never' }],
    ['json', { outputFile: 'test-results/results.json' }],
    ['junit', { outputFile: 'test-results/junit.xml' }],
  ],
  timeout: 120000,
  expect: {
    timeout: 10000,
    toHaveScreenshot: { threshold: 0.1, maxDiffPixels: 100 },
  },
  use: {
    baseURL: 'http://localhost:3000',
    trace: 'on-first-retry',
    screenshot: 'only-on-failure',
    video: 'retain-on-failure',
    actionTimeout: 15000,
    navigationTimeout: 30000,
  },
  projects: [
    ...matrixProjects,

    // Specialized project for stress tests
    {
      name: 'stress',
      use: { ...devices['Desktop Chrome'] },
      testMatch: '**/stress/*.spec.ts',
    },

    // Specialized project for chaos/falsification tests
    {
      name: 'chaos',
      use: { ...devices['Desktop Chrome'] },
      testMatch: '**/chaos/*.spec.ts',
    },

    // Specialized project for SOAP protocol tests
    {
      name: 'soap',
      use: { ...devices['Desktop Chrome'] },
      testMatch: '**/soap/*.spec.ts',
    },

    // Specialized project for accessibility tests
    {
      name: 'a11y',
      use: { ...devices['Desktop Chrome'] },
      testMatch: '**/a11y/*.spec.ts',
    },
  ],
  webServer: {
    command: 'npm run dev',
    url: 'http://localhost:3000',
    reuseExistingServer: !process.env.CI,
    timeout: 120000,
    env: {
      SYNEVID_DAEMON_URL: 'http://127.0.0.1:3333',
      // Playwright env values are literal (no shell expansion): the previous
      // '${LOOPBACK_TOKEN}' was passed through verbatim. Allow override,
      // default to the shared test token (tests/support TEST_TOKEN).
      SYNEVID_LOOPBACK_TOKEN: process.env.SYNEVID_LOOPBACK_TOKEN || 'test-token-123',
    },
  },
});
