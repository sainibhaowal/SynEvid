# Instructions

- Following Playwright test failed.
- Explain why, be concise, respect Playwright best practices.
- Provide a snippet of code with the fix, if possible.

# Test info

- Name: a11y\accessibility.spec.ts >> Phase 8: Accessibility Compliance >> screen reader announcements for state changes
- Location: e2e\a11y\accessibility.spec.ts:199:3

# Error details

```
Test timeout of 30000ms exceeded while running "beforeEach" hook.
```

```
Error: page.waitForLoadState: Test timeout of 30000ms exceeded.
```

# Page snapshot

```yaml
- generic [active] [ref=e1]:
  - generic [ref=e2]:
    - banner [ref=e3]:
      - generic [ref=e4]:
        - generic [ref=e5]:
          - generic [ref=e6] [cursor=pointer]:
            - img "SynEvid Logo" [ref=e8]
            - generic "SynEvid Deterministic Engine Online" [ref=e9]
          - generic [ref=e10]:
            - generic [ref=e11]:
              - generic [ref=e12]: SYNEVID
              - generic [ref=e13]: v0.6.0
            - generic [ref=e14]: Offline Verification & Reactive Cockpit
        - generic [ref=e15]:
          - generic [ref=e21]: "Repo:"
          - combobox [disabled] [ref=e22] [cursor=pointer]:
            - option "No repository connected" [selected]
          - button "Remove saved repository registration" [disabled] [ref=e23]
          - button "Connect" [ref=e27] [cursor=pointer]
      - generic [ref=e30]:
        - generic "Bi-directional live event bus connection status" [ref=e31]: CONNECTING
        - generic [ref=e34]: "COVERAGE: UNCONNECTED"
        - generic [ref=e39]: PASS
        - button "Open Interactive Native Terminal (Alt+7)" [ref=e44] [cursor=pointer]
        - button "Manual" [ref=e47] [cursor=pointer]
        - button "Inspect registered plugins & capabilities" [ref=e51] [cursor=pointer]
        - button "Re-fetch latest snapshot telemetry" [ref=e53] [cursor=pointer]
        - button "Switch to Light Mode" [ref=e59] [cursor=pointer]
    - generic [ref=e66]:
      - complementary [ref=e67]:
        - generic [ref=e68]:
          - button "Repositories (Alt+1)" [ref=e69] [cursor=pointer]
          - button "Code Universe (Alt+2)" [ref=e75] [cursor=pointer]
          - button "Blast Simulator (Alt+3)" [ref=e83] [cursor=pointer]
          - button "Git Galaxy (Alt+4)" [ref=e86] [cursor=pointer]
          - button "Trajectory & Jobs (Alt+5)" [ref=e91] [cursor=pointer]
          - button "Gates & Policy (Alt+6)" [ref=e94] [cursor=pointer]
          - button "AI MCP Cockpit (Alt+7)" [ref=e98] [cursor=pointer]
          - button "Settings & Plugins (Alt+8)" [ref=e102] [cursor=pointer]
        - generic [ref=e104]:
          - button "Open Manual for Code Universe" [ref=e105] [cursor=pointer]
          - button "Collapse Context Drawer (Ctrl+[)" [ref=e108] [cursor=pointer]
      - complementary [ref=e112]:
        - generic [ref=e114]:
          - generic [ref=e115]:
            - generic [ref=e116]:
              - generic [ref=e117]: Explorer
              - button "Rescan repository in real-time" [ref=e118] [cursor=pointer]
            - generic [ref=e122]:
              - button "Expand All Folders" [ref=e123] [cursor=pointer]
              - button "Collapse All Folders" [ref=e127] [cursor=pointer]
              - generic "0 Files in 0 Folders" [ref=e131]: 0 Files
          - textbox "Filter repo files & folders..." [ref=e136]
          - generic [ref=e137]:
            - generic [ref=e138]:
              - generic [ref=e139]: Repository Tree
              - generic [ref=e140]: • 0 folders
            - tree "Repository files and folders" [ref=e141]:
              - generic [ref=e142]: Scanning repository structure...
        - generic [ref=e143]:
          - button "Open Gates & Policy" [ref=e144] [cursor=pointer]
          - button "Export Report" [ref=e148] [cursor=pointer]
      - main [ref=e153]:
        - generic [ref=e154]:
          - heading "Canvas loading independently" [level=3] [ref=e164]
          - paragraph [ref=e165]: Scheduling canvas work
          - generic [ref=e168]: Cockpit, explorer, simulator, and navigation remain available
    - contentinfo [ref=e170]:
      - generic [ref=e171]:
        - generic [ref=e172]: main
        - generic [ref=e178]: •
        - generic [ref=e179]: •
        - generic [ref=e180]:
          - text: "Snapshot:"
          - strong [ref=e181]: no-active-
      - generic [ref=e182]:
        - generic [ref=e183]: "Daemon: 127.0.0.1:3333"
        - generic [ref=e184]: •
        - generic [ref=e185]: "WAL: .autopsy/storage.db"
        - generic [ref=e186]: •
        - generic [ref=e187]:
          - text: "Precision: 10"
          - superscript [ref=e188]: "-4"
  - button "Open Next.js Dev Tools" [ref=e194] [cursor=pointer]
  - alert [ref=e198]
```

# Test source

```ts
  1   | // Phase 8: Accessibility Tests (WCAG 2.1 AA)
  2   | 
  3   | import { test, expect } from '@playwright/test';
  4   | import AxeBuilder from '@axe-core/playwright';
  5   | 
  6   | test.describe('Phase 8: Accessibility Compliance', () => {
  7   |   test.beforeEach(async ({ page }) => {
  8   |     await page.goto('/');
> 9   |     await page.waitForLoadState('networkidle');
      |                ^ Error: page.waitForLoadState: Test timeout of 30000ms exceeded.
  10  |   });
  11  | 
  12  |   test('no critical accessibility violations on all pages', async ({ page }) => {
  13  |     await page.evaluate(() => {
  14  |       // @ts-ignore
  15  |       window.__TEST_SET_STATE__('ready');
  16  |     });
  17  |     await page.waitForSelector('[data-ui-state="ready"]');
  18  | 
  19  |     const accessibilityScanResults = await new AxeBuilder({ page })
  20  |       .withTags(['wcag2a', 'wcag2aa', 'wcag21a', 'wcag21aa'])
  21  |       .analyze();
  22  | 
  23  |     expect(accessibilityScanResults.violations).toEqual([]);
  24  |   });
  25  | 
  26  |   test('no critical accessibility violations in all 14 states', async ({ page }) => {
  27  |     const states = [
  28  |       'no-repository', 'connecting', 'scanning', 'ready', 'stale',
  29  |       'reconnecting', 'partial-coverage', 'unknown-behavior',
  30  |       'failed-analysis', 'unavailable-daemon', 'empty-result',
  31  |       'auth-failure', 'cancellation', 'truncation',
  32  |     ];
  33  | 
  34  |     for (const state of states) {
  35  |       await page.evaluate((s) => {
  36  |         // @ts-ignore
  37  |         window.__TEST_SET_STATE__(s);
  38  |       }, state);
  39  |       await page.waitForSelector(`[data-ui-state="${state}"]`, { timeout: 5000 });
  40  | 
  41  |       const results = await new AxeBuilder({ page })
  42  |         .withTags(['wcag2a', 'wcag2aa'])
  43  |         .analyze();
  44  | 
  45  |       expect(results.violations).toEqual([]);
  46  |     }
  47  |   });
  48  | 
  49  |   test('keyboard navigation works for all interactive elements', async ({ page }) => {
  50  |     await page.evaluate(() => {
  51  |       // @ts-ignore
  52  |       window.__TEST_SET_STATE__('ready');
  53  |     });
  54  |     await page.waitForSelector('[data-ui-state="ready"]');
  55  | 
  56  |     // Tab through all focusable elements
  57  |     const focusableSelectors = [
  58  |       'button:not([disabled])',
  59  |       'a[href]',
  60  |       'input:not([disabled])',
  61  |       'select:not([disabled])',
  62  |       'textarea:not([disabled])',
  63  |       '[tabindex]:not([tabindex="-1"])',
  64  |       '[role="button"]:not([disabled])',
  65  |       '[role="link"]',
  66  |       '[role="menuitem"]',
  67  |       '[role="tab"]',
  68  |       '[role="option"]',
  69  |     ].join(',');
  70  | 
  71  |     await page.keyboard.press('Tab');
  72  |     let previousFocus = await page.locator(':focus').getAttribute('data-testid');
  73  | 
  74  |     for (let i = 0; i < 20; i++) {
  75  |       await page.keyboard.press('Tab');
  76  |       const currentFocus = await page.locator(':focus').getAttribute('data-testid');
  77  |       expect(currentFocus).not.toBe(previousFocus);
  78  |       previousFocus = currentFocus;
  79  |     }
  80  |   });
  81  | 
  82  |   test('visible focus indicators on all interactive elements', async ({ page }) => {
  83  |     await page.evaluate(() => {
  84  |       // @ts-ignore
  85  |       window.__TEST_SET_STATE__('ready');
  86  |     });
  87  |     await page.waitForSelector('[data-ui-state="ready"]');
  88  | 
  89  |     const interactive = page.locator('button, a, input, select, textarea, [role="button"], [role="link"], [tabindex]:not([tabindex="-1"])');
  90  |     const count = await interactive.count();
  91  | 
  92  |     for (let i = 0; i < count; i++) {
  93  |       const element = interactive.nth(i);
  94  |       await element.focus();
  95  |       const styles = await element.evaluate((el) => {
  96  |         const computed = window.getComputedStyle(el);
  97  |         return {
  98  |           outline: computed.outline,
  99  |           outlineWidth: computed.outlineWidth,
  100 |           outlineStyle: computed.outlineStyle,
  101 |           outlineColor: computed.outlineColor,
  102 |           boxShadow: computed.boxShadow,
  103 |         };
  104 |       });
  105 |       // Must have visible focus indicator (not just color)
  106 |       const hasFocusIndicator =
  107 |         styles.outlineWidth !== '0px' ||
  108 |         styles.outlineStyle !== 'none' ||
  109 |         styles.boxShadow !== 'none';
```