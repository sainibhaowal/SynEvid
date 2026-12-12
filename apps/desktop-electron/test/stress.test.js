'use strict';

// Phase 9: Electron Stress Tests — EXPLICIT SKIP (documented gap).
//
// The previous version required a packaged app at `dist/` (absent in a
// source checkout; its `before()` threw) and spawned a bare `electron`
// command (not on PATH). It never ran successfully anywhere.
//
// Real coverage instead:
// - Resource-bounds/stress behaviour: Rust suites `tests/stress`
//   (memory/CPU/large-repo/concurrent clients) — in CI.
// - Browser UI stress: `apps/web/e2e/stress/*.spec.ts` (Playwright).
// - Electron launch under packaged runtime: `test/smoke.test.js`,
//   `test/package-runtime.test.js`.
//
// A future real Electron stress test should launch via
// `node scripts/start.js` (resolves the Electron binary correctly) or the
// packaged smoke harness — not a bare `electron` spawn of `dist/`.
//
// Tracked in docs/tests/BEHAVIORAL_COVERAGE_MATRIX.md Known gaps.
// This skip is explicit per Gate G9 check 22 (no hidden skips).

const { test } = require('node:test');

test('Electron Stress Tests', {
  skip:
    'Required nonexistent dist/ packaged app + bare electron spawn (removed 2026-12-13); ' +
    'real stress coverage is tests/stress (Rust) + Playwright stress specs. ' +
    'See docs/tests/BEHAVIORAL_COVERAGE_MATRIX.md Known gaps.',
}, () => {});
