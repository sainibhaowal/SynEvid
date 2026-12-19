import assert from 'node:assert/strict';
import test from 'node:test';
import { resolveRequestId } from '../dist/cli.js';

test('Phase 11 resolveRequestId honors valid IDs and regenerates invalid/empty ones', () => {
  assert.equal(resolveRequestId('cli-42#7'), 'cli-42#7');
  const first = resolveRequestId('bad id\n');
  const second = resolveRequestId('');
  const third = resolveRequestId('x'.repeat(129));
  assert.match(first, /^mcp#\d+$/);
  assert.match(second, /^mcp#\d+$/);
  assert.match(third, /^mcp#\d+$/);
  assert.notEqual(first, second);
  assert.notEqual(second, third);
});
