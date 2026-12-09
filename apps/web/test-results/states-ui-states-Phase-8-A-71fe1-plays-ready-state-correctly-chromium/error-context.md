# Instructions

- Following Playwright test failed.
- Explain why, be concise, respect Playwright best practices.
- Provide a snippet of code with the fix, if possible.

# Test info

- Name: states\ui-states.spec.ts >> Phase 8: All 14 Required UI States >> displays ready state correctly
- Location: e2e\states\ui-states.spec.ts:30:5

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
  1   | // Phase 8: Playwright Tests for All 14 Required UI States
  2   | // Each state must be testable and visible
  3   | 
  4   | import { test, expect } from '@playwright/test';
  5   | 
  6   | const STATES = [
  7   |   'no-repository',
  8   |   'connecting',
  9   |   'scanning',
  10  |   'ready',
  11  |   'stale',
  12  |   'reconnecting',
  13  |   'partial-coverage',
  14  |   'unknown-behavior',
  15  |   'failed-analysis',
  16  |   'unavailable-daemon',
  17  |   'empty-result',
  18  |   'auth-failure',
  19  |   'cancellation',
  20  |   'truncation',
  21  | ] as const;
  22  | 
  23  | test.describe('Phase 8: All 14 Required UI States', () => {
  24  |   test.beforeEach(async ({ page }) => {
  25  |     await page.goto('/');
> 26  |     await page.waitForLoadState('networkidle');
      |                ^ Error: page.waitForLoadState: Test timeout of 30000ms exceeded.
  27  |   });
  28  | 
  29  |   for (const state of STATES) {
  30  |     test(`displays ${state} state correctly`, async ({ page }) => {
  31  |       // Navigate to state via test harness
  32  |       await page.evaluate((s) => {
  33  |         // @ts-ignore - test helper exposed by app
  34  |         window.__TEST_SET_STATE__(s);
  35  |       }, state);
  36  | 
  37  |       // Wait for state to render
  38  |       await page.waitForSelector(`[data-ui-state="${state}"]`, { timeout: 5000 });
  39  | 
  40  |       // Verify state is visible
  41  |       const stateElement = page.locator(`[data-ui-state="${state}"]`);
  42  |       await expect(stateElement).toBeVisible();
  43  | 
  44  |       // Verify state has proper ARIA
  45  |       await expect(stateElement).toHaveAttribute('role', 'status');
  46  | 
  47  |       // Take screenshot for visual regression
  48  |       await expect(page).toHaveScreenshot(`ui-state-${state}.png`, {
  49  |         fullPage: true,
  50  |         animations: 'disabled',
  51  |       });
  52  |     });
  53  |   }
  54  | 
  55  |   test('state transitions are accessible', async ({ page }) => {
  56  |     // Test keyboard navigation between states
  57  |     await page.keyboard.press('Tab');
  58  |     await expect(page.locator(':focus')).toBeVisible();
  59  | 
  60  |     // Verify focus indicators
  61  |     const focused = page.locator(':focus');
  62  |     await expect(focused).toHaveCSS('outline', /none|0px/); // Custom focus styles
  63  |   });
  64  | });
  65  | 
  66  | test.describe('Evidence Panel - Scope, Coverage, Provenance, Recovery', () => {
  67  |   test.beforeEach(async ({ page }) => {
  68  |     await page.goto('/');
  69  |     await page.waitForLoadState('networkidle');
  70  |     await page.evaluate(() => {
  71  |       // @ts-ignore
  72  |       window.__TEST_SET_STATE__('ready');
  73  |     });
  74  |     await page.waitForSelector('[data-ui-state="ready"]');
  75  |   });
  76  | 
  77  |   test('shows scope for impact analysis', async ({ page }) => {
  78  |     await page.evaluate(() => {
  79  |       // @ts-ignore
  80  |       window.__TEST_SHOW_EVIDENCE__({
  81  |         scope: {
  82  |           operation: 'IMPACT',
  83  |           seedSymbols: ['UserService.calculateTotal'],
  84  |           maxDepth: 3,
  85  |           budget: 1000,
  86  |           edgeKinds: ['calls', 'imports'],
  87  |           timestamp: Date.now(),
  88  |         },
  89  |       });
  90  |     });
  91  | 
  92  |     await expect(page.locator('[data-testid="evidence-scope"]')).toBeVisible();
  93  |     await expect(page.locator('text=IMPACT')).toBeVisible();
  94  |     await expect(page.locator('text=UserService.calculateTotal')).toBeVisible();
  95  |   });
  96  | 
  97  |   test('shows coverage breakdown', async ({ page }) => {
  98  |     await page.evaluate(() => {
  99  |       // @ts-ignore
  100 |       window.__TEST_SHOW_EVIDENCE__({
  101 |         gaps: [
  102 |           { kind: 'DYNAMIC_IMPORT', description: 'Dynamic imports prevent complete analysis', affectedSymbols: ['Symbol1'], files: [], severity: 'HIGH' },
  103 |         ],
  104 |       });
  105 |     });
  106 | 
  107 |     await expect(page.locator('[data-testid="evidence-gaps"]')).toBeVisible();
  108 |     await expect(page.locator('text=DYNAMIC_IMPORT')).toBeVisible();
  109 |     await expect(page.locator('text=Dynamic imports')).toBeVisible();
  110 |   });
  111 | 
  112 |   test('shows provenance', async ({ page }) => {
  113 |     await page.evaluate(() => {
  114 |       // @ts-ignore
  115 |       window.__TEST_SHOW_EVIDENCE__({
  116 |         provenance: {
  117 |           source: 'DAEMON',
  118 |           daemonVersion: '0.6.0',
  119 |           analysisDurationMs: 1234,
  120 |           cacheHit: false,
  121 |           warnings: [],
  122 |         },
  123 |       });
  124 |     });
  125 | 
  126 |     await expect(page.locator('[data-testid="evidence-provenance"]')).toBeVisible();
```