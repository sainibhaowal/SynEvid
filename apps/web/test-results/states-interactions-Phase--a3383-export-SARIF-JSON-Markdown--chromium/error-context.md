# Instructions

- Following Playwright test failed.
- Explain why, be concise, respect Playwright best practices.
- Provide a snippet of code with the fix, if possible.

# Test info

- Name: states\interactions.spec.ts >> Phase 8: UI Interactions >> report export (SARIF, JSON, Markdown)
- Location: e2e\states\interactions.spec.ts:77:3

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
          - heading "Repository analysis unavailable" [level=3] [ref=e162]
          - paragraph [ref=e163]: Failed to fetch
    - contentinfo [ref=e164]:
      - generic [ref=e165]:
        - generic [ref=e166]: main
        - generic [ref=e172]: •
        - generic [ref=e173]: •
        - generic [ref=e174]:
          - text: "Snapshot:"
          - strong [ref=e175]: no-active-
      - generic [ref=e176]:
        - generic [ref=e177]: "Daemon: 127.0.0.1:3333"
        - generic [ref=e178]: •
        - generic [ref=e179]: "WAL: .autopsy/storage.db"
        - generic [ref=e180]: •
        - generic [ref=e181]:
          - text: "Precision: 10"
          - superscript [ref=e182]: "-4"
  - button "Open Next.js Dev Tools" [ref=e188] [cursor=pointer]:
    - generic [ref=e191]:
      - text: Compiling
      - generic [ref=e192]:
        - generic [ref=e193]: .
        - generic [ref=e194]: .
        - generic [ref=e195]: .
  - alert [ref=e196]
```

# Test source

```ts
  1   | // Phase 8: Interaction Tests
  2   | // Filtering, selection, slider, report export, reconnect
  3   | 
  4   | import { test, expect } from '@playwright/test';
  5   | 
  6   | test.describe('Phase 8: UI Interactions', () => {
  7   |   test.beforeEach(async ({ page }) => {
  8   |     await page.goto('/');
> 9   |     await page.waitForLoadState('networkidle');
      |                ^ Error: page.waitForLoadState: Test timeout of 30000ms exceeded.
  10  |     await page.evaluate(() => {
  11  |       // @ts-ignore
  12  |       window.__TEST_SET_STATE__('ready');
  13  |     });
  14  |     await page.waitForSelector('[data-ui-state="ready"]');
  15  |   });
  16  | 
  17  |   test('filtering in evidence panel', async ({ page }) => {
  18  |     // Show evidence with multiple findings
  19  |     await page.evaluate(() => {
  20  |       // @ts-ignore
  21  |       window.__TEST_SHOW_EVIDENCE__({
  22  |         affected: {
  23  |           damagedCallers: [
  24  |             { stableId: '1', qualifiedName: 'ServiceA.method1', filePath: 'a.ts', line: 1, column: 1, diagnostic: 'test', severity: 'HIGH', callPath: [] },
  25  |             { stableId: '2', qualifiedName: 'ServiceB.method2', filePath: 'b.ts', line: 2, column: 2, diagnostic: 'test', severity: 'MEDIUM', callPath: [] },
  26  |             { stableId: '3', qualifiedName: 'ServiceC.method3', filePath: 'c.ts', line: 3, column: 3, diagnostic: 'test', severity: 'LOW', callPath: [] },
  27  |           ],
  28  |           newlyDeadSymbols: [],
  29  |           brokenImports: [],
  30  |           syntaxErrors: [],
  31  |           totalAffected: 3,
  32  |         },
  33  |       });
  34  |     });
  35  | 
  36  |     // Filter by severity
  37  |     await page.click('[data-testid="filter-severity"]');
  38  |     await page.click('[data-testid="filter-severity-high"]');
  39  | 
  40  |     await expect(page.locator('text=ServiceA.method1')).toBeVisible();
  41  |     await expect(page.locator('text=ServiceB.method2')).not.toBeVisible();
  42  |     await expect(page.locator('text=ServiceC.method3')).not.toBeVisible();
  43  |   });
  44  | 
  45  |   test('selection in graph/canvas', async ({ page }) => {
  46  |     await page.waitForSelector('canvas[data-testid="code-universe-3d"]', { timeout: 10000 });
  47  | 
  48  |     // Click on a node
  49  |     await page.evaluate(() => {
  50  |       // @ts-ignore
  51  |       window.__TEST_SELECT_NODE__('UserService');
  52  |     });
  53  | 
  54  |     await page.waitForTimeout(500);
  55  | 
  56  |     // Evidence panel should update
  57  |     await expect(page.locator('[data-testid="evidence-panel"]')).toBeVisible();
  58  |     await expect(page.locator('text=UserService')).toBeVisible();
  59  |   });
  60  | 
  61  |   test('slider for max depth / budget', async ({ page }) => {
  62  |     // Impact analysis with adjustable depth
  63  |     await page.evaluate(() => {
  64  |       // @ts-ignore
  65  |       window.__TEST_SET_STATE__('scanning');
  66  |     });
  67  |     await page.waitForSelector('[data-ui-state="scanning"]');
  68  | 
  69  |     const depthSlider = page.locator('[data-testid="max-depth-slider"]');
  70  |     await expect(depthSlider).toBeVisible();
  71  | 
  72  |     // Change depth
  73  |     await depthSlider.fill('5');
  74  |     await expect(page.locator('[data-testid="max-depth-value"]')).toHaveValue('5');
  75  |   });
  76  | 
  77  |   test('report export (SARIF, JSON, Markdown)', async ({ page }) => {
  78  |     await page.evaluate(() => {
  79  |       // @ts-ignore
  80  |       window.__TEST_SHOW_EVIDENCE__({
  81  |         scope: { operation: 'VERIFY', seedSymbols: [], maxDepth: null, budget: null, edgeKinds: [], timestamp: Date.now() },
  82  |         gaps: [],
  83  |         provenance: { source: 'DAEMON', daemonVersion: '0.6.0', analysisDurationMs: 100, cacheHit: false, warnings: [] },
  84  |         affected: { damagedCallers: [], newlyDeadSymbols: [], brokenImports: [], syntaxErrors: [], totalAffected: 0 },
  85  |         baseline: { snapshotId: 'snap1', commitOid: 'abc', commitShort: 'abc123', branch: 'main', timestamp: Date.now(), blake3Digest: 'digest' },
  86  |         session: null,
  87  |         receipt: { digest: 'digest', operationId: 'op1', timestamp: Date.now(), verified: true },
  88  |         recovery: null,
  89  |       });
  90  |     });
  91  | 
  92  |     // Export SARIF
  93  |     const downloadPromise = page.waitForEvent('download');
  94  |     await page.click('[data-testid="export-sarif"]');
  95  |     const download = await downloadPromise;
  96  |     expect(download.suggestedFilename()).toMatch(/\.sarif$/);
  97  | 
  98  |     // Export JSON
  99  |     const downloadPromise2 = page.waitForEvent('download');
  100 |     await page.click('[data-testid="export-json"]');
  101 |     const download2 = await downloadPromise2;
  102 |     expect(download2.suggestedFilename()).toMatch(/\.json$/);
  103 | 
  104 |     // Export Markdown
  105 |     const downloadPromise3 = page.waitForEvent('download');
  106 |     await page.click('[data-testid="export-markdown"]');
  107 |     const download3 = await downloadPromise3;
  108 |     expect(download3.suggestedFilename()).toMatch(/\.md$/);
  109 |   });
```