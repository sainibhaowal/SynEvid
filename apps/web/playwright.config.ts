// Phase 9: Playwright Test Configuration - Production Grade
// 4 browsers × 4 modes = 16 browser configurations
// 215 test cases across all layers

import { defineConfig, devices } from '@playwright/test';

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
    // Standard browser configurations
    {
      name: 'chromium',
      use: { ...devices['Desktop Chrome'] },
    },
    {
      name: 'firefox',
      use: { ...devices['Desktop Firefox'] },
    },
    {
      name: 'webkit',
      use: { ...devices['Desktop Safari'] },
    },
    {
      name: 'chromium-headless-shell',
      use: { ...devices['Desktop Chrome'], channel: 'chromium-headless-shell' },
    },
    
    // Reduced motion configurations
    {
      name: 'chromium-reduced-motion',
      use: { ...devices['Desktop Chrome'], reducedMotion: 'reduce' },
    },
    {
      name: 'firefox-reduced-motion',
      use: { ...devices['Desktop Firefox'], reducedMotion: 'reduce' },
    },
    {
      name: 'webkit-reduced-motion',
      use: { ...devices['Desktop Safari'], reducedMotion: 'reduce' },
    },
    {
      name: 'chromium-headless-shell-reduced-motion',
      use: { ...devices['Desktop Chrome'], channel: 'chromium-headless-shell', reducedMotion: 'reduce' },
    },
    
    // High contrast configurations
    {
      name: 'chromium-high-contrast',
      use: { ...devices['Desktop Chrome'], colorScheme: 'dark', forcedColors: 'active' },
    },
    {
      name: 'firefox-high-contrast',
      use: { ...devices['Desktop Firefox'], colorScheme: 'dark', forcedColors: 'active' },
    },
    {
      name: 'webkit-high-contrast',
      use: { ...devices['Desktop Safari'], colorScheme: 'dark', forcedColors: 'active' },
    },
    {
      name: 'chromium-headless-shell-high-contrast',
      use: { ...devices['Desktop Chrome'], channel: 'chromium-headless-shell', colorScheme: 'dark', forcedColors: 'active' },
    },
    
    // Reduced motion + High contrast combinations
    {
      name: 'chromium-reduced-motion-high-contrast',
      use: { ...devices['Desktop Chrome'], reducedMotion: 'reduce', colorScheme: 'dark', forcedColors: 'active' },
    },
    {
      name: 'firefox-reduced-motion-high-contrast',
      use: { ...devices['Desktop Firefox'], reducedMotion: 'reduce', colorScheme: 'dark', forcedColors: 'active' },
    },
    {
      name: 'webkit-reduced-motion-high-contrast',
      use: { ...devices['Desktop Safari'], reducedMotion: 'reduce', colorScheme: 'dark', forcedColors: 'active' },
    },
    {
      name: 'chromium-headless-shell-reduced-motion-high-contrast',
      use: { ...devices['Desktop Chrome'], channel: 'chromium-headless-shell', reducedMotion: 'reduce', colorScheme: 'dark', forcedColors: 'active' },
    },
    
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
    timeout: 60000,
    env: {
      SYNEVID_DAEMON_URL: 'http://127.0.0.1:3333',
      // Playwright env values are literal (no shell expansion): the previous
      // '${LOOPBACK_TOKEN}' was passed through verbatim. Allow override,
      // default to the shared test token (tests/support TEST_TOKEN).
      SYNEVID_LOOPBACK_TOKEN: process.env.SYNEVID_LOOPBACK_TOKEN || 'test-token-123',
    },
  },
});