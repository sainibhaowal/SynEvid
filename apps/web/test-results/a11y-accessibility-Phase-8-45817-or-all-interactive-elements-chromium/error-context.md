# Instructions

- Following Playwright test failed.
- Explain why, be concise, respect Playwright best practices.
- Provide a snippet of code with the fix, if possible.

# Test info

- Name: a11y\accessibility.spec.ts >> Phase 8: Accessibility Compliance >> keyboard navigation works for all interactive elements
- Location: e2e\a11y\accessibility.spec.ts:49:3

# Error details

```
Test timeout of 30000ms exceeded while running "beforeEach" hook.
```

```
TimeoutError: page.goto: Timeout 30000ms exceeded.
Call log:
  - navigating to "http://localhost:3000/", waiting until "load"

```

```
Tearing down "context" exceeded the test timeout of 30000ms.
```

# Page snapshot

```yaml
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
      - generic "Bi-directional live event bus connection status" [ref=e31]: "LIVE #0"
      - generic [ref=e34]: "COVERAGE: READY"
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
        - heading "Connect a repository to explore its graph" [level=3] [ref=e162]
        - paragraph [ref=e163]: The canvas will show persisted symbols and verified dependency edges from the selected repository.
  - contentinfo [ref=e164]:
    - generic [ref=e165]:
      - generic [ref=e166]: main
      - generic [ref=e172]: •
      - generic [ref=e173]: •
      - generic [ref=e174]:
        - text: "Snapshot:"
        - strong [ref=e175]: snap_init
    - generic [ref=e176]:
      - generic [ref=e177]: "Daemon: 127.0.0.1:3333"
      - generic [ref=e178]: •
      - generic [ref=e179]: "WAL: .autopsy/storage.db"
      - generic [ref=e180]: •
      - generic [ref=e181]:
        - text: "Precision: 10"
        - superscript [ref=e182]: "-4"
```