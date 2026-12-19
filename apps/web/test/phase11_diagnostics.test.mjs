import assert from 'node:assert/strict';
import test from 'node:test';
import { buildDiagnosticsViewModel } from '../src/viewmodels/diagnostics.ts';

test('diagnostics view-model reports no-daemon honestly without synthesized numbers', () => {
  const vm = buildDiagnosticsViewModel({ daemonReachable: false });
  assert.equal(vm.state, 'no-daemon');
  assert.equal(vm.statusLabel, 'unavailable');
  assert.equal(vm.versionLabel, 'unavailable');
  assert.equal(vm.uptimeLabel, 'not measured');
  assert.equal(vm.queueDepthLabel, 'not measured');
  assert.equal(vm.lastEventSeqLabel, 'not measured');
  assert.equal(vm.digestLabel, 'unavailable');
  assert.equal(vm.logTail.length, 0);
  assert.equal(vm.redactionTotal, 0);
  assert.ok(vm.recoveryAction);
});

test('diagnostics view-model reports error state and preserves partial measured health', () => {
  const vm = buildDiagnosticsViewModel({
    daemonReachable: true,
    errorMessage: 'ERR-TIMEOUT-408: request timed out',
    health: { version: '0.7.3', uptime_secs: 42 },
  });
  assert.equal(vm.state, 'error');
  assert.equal(vm.statusLabel, 'ERROR');
  assert.equal(vm.versionLabel, '0.7.3');
  assert.equal(vm.uptimeLabel, '42s');
  assert.equal(vm.queueDepthLabel, 'not measured');
  assert.equal(vm.lastEventSeqLabel, 'not measured');
  assert.equal(vm.recoveryAction, 'ERR-TIMEOUT-408: request timed out');
});

test('diagnostics view-model reports empty when reachable with no log tail', () => {
  const vm = buildDiagnosticsViewModel({
    daemonReachable: true,
    health: { status: 'ok', version: '0.7.3' },
  });
  assert.equal(vm.state, 'empty');
  assert.equal(vm.statusLabel, 'ok');
  assert.equal(vm.versionLabel, '0.7.3');
  assert.equal(vm.uptimeLabel, 'not measured');
  assert.equal(vm.digestLabel, 'unavailable');
  assert.equal(vm.recoveryAction, null);
});

test('diagnostics view-model reports ready with real bundle fields and redaction total', () => {
  const vm = buildDiagnosticsViewModel({
    daemonReachable: true,
    bundle: {
      manifest: {
        format: 'synevid-diagnostics/1',
        created_by: 'autopsy-daemon 0.7.3',
        redactions: { bearer_token: 2, home_path: 1 },
      },
      health: {
        status: 'ok',
        version: '0.7.3',
        uptime_secs: 120,
        live_queue_depth: 3,
        last_event_seq: 99,
        storage_recovery: { message: 'Recovered index' },
      },
      log_tail: [
        {
          timestamp: '2026-12-19T12:00:00Z',
          severity: 'info',
          component: 'autopsy-daemon',
          operation_id: 'blake3:abc',
          request_id: 'req-1',
          status: 'OK',
          error_code: null,
          duration_ms: 1.5,
          budget_ms: null,
          budget_exhausted: false,
          message: 'GET /api/v1/health -> 200',
        },
      ],
      evidence_digest: 'blake3:deadbeef',
    },
  });
  assert.equal(vm.state, 'ready');
  assert.equal(vm.statusLabel, 'ok');
  assert.equal(vm.uptimeLabel, '120s');
  assert.equal(vm.queueDepthLabel, '3');
  assert.equal(vm.lastEventSeqLabel, '99');
  assert.equal(vm.digestLabel, 'blake3:deadbeef');
  assert.equal(vm.redactionTotal, 3);
  assert.equal(vm.recoveryAction, 'Recovered index');
  assert.equal(vm.logTail.length, 1);
});
