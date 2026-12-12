'use strict';

// Phase 9: Electron SOAP Protocol Tests — EXPLICIT SKIP (documented gap).
//
// The previous version of this file asserted a SOAP HTTP server on
// http://127.0.0.1:3001 (/health, /soap/device, ...) launched from a
// `dist/` app via a bare `electron` command. None of that exists:
//
// - `apps/desktop-electron/src/main.js` implements no SOAP server; :3001
//   appears only in Content-Security-Policy allowances for the cockpit dev
//   server. Daemon health is at the daemon port (`/api/v1/health`).
// - There is no packaged `dist/` app in a source checkout
//   (`npm run build:runtime` / electron-builder produce one).
// - `electron` is not on PATH; the binary is resolved via
//   `require('electron')` (see scripts/start.js).
//
// Real coverage instead:
// - SOAP protocol behaviour: Rust suite `tests/soap` (envelope, fault,
//   attachment, WS-Addressing, WS-Security) — behavioral, in CI.
// - Electron launch/health/analysis/shutdown: `test/smoke.test.js`
//   (packaged runtime, SYNEVID_PACKAGED_APP) and `test/desktop.test.js`.
//
// Tracked as a Known gap in docs/tests/BEHAVIORAL_COVERAGE_MATRIX.md.
// This skip is explicit per Gate G9 check 22 (no hidden skips).

const { test } = require('node:test');

test('Electron SOAP Tests', {
  skip:
    'No SOAP server exists in desktop-electron (invented :3001 endpoints removed 2026-12-13); ' +
    'real SOAP coverage is tests/soap (Rust, CI). See docs/tests/BEHAVIORAL_COVERAGE_MATRIX.md Known gaps.',
}, () => {});
