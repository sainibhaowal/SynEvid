import test from 'node:test';
import assert from 'node:assert/strict';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import fs from 'node:fs';
import os from 'node:os';
import { createAutopsyMcpServer } from '../dist/server.js';
import {
  runAutopsy as runAutopsyCommand,
  resolveAutopsyBinary,
  pinningFlags,
  pinnedSnapshotId,
  resolveTimeoutMs,
  resolveMaxBufferBytes,
  resolveBudgetMs,
} from '../dist/cli.js';
import { evidenceEnvelope, refusedEnvelope, repairAdviceFromStderr } from '../dist/evidence.js';
import { resolveAgainstRepoRoot, resolveDaemonEndpoint, daemonHeaders } from '../dist/server.js';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const REPO_API_ROOT = path.resolve(__dirname, '../../../benchmarks/corpus/repo-api');

test('MCP daemon endpoint honors only explicit loopback origins', () => {
  const saved = process.env.SYNEVID_DAEMON_URL;
  try {
    process.env.SYNEVID_DAEMON_URL = 'http://127.0.0.1:3343';
    assert.equal(resolveDaemonEndpoint('/api/v1/health'), 'http://127.0.0.1:3343/api/v1/health');
    process.env.SYNEVID_DAEMON_URL = 'http://example.com:3343';
    assert.throws(() => resolveDaemonEndpoint('/api/v1/health'), /loopback origin/);
    process.env.SYNEVID_DAEMON_URL = 'http://127.0.0.1:3343/base';
    assert.throws(() => resolveDaemonEndpoint('/api/v1/health'), /loopback origin/);
  } finally {
    if (saved === undefined) delete process.env.SYNEVID_DAEMON_URL;
    else process.env.SYNEVID_DAEMON_URL = saved;
  }
});

test('MCP daemon reads the current bearer credential from the configured token file', () => {
  const tokenFile = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'synevid-mcp-token-')), 'token');
  const savedToken = process.env.SYNEVID_LOOPBACK_TOKEN;
  const savedTokenFile = process.env.SYNEVID_MCP_TOKEN_FILE;
  try {
    fs.writeFileSync(tokenFile, 'credential-for-test\n', { mode: 0o600 });
    delete process.env.SYNEVID_LOOPBACK_TOKEN;
    process.env.SYNEVID_MCP_TOKEN_FILE = tokenFile;
    assert.equal(daemonHeaders().Authorization, 'Bearer credential-for-test');
  } finally {
    if (savedToken === undefined) delete process.env.SYNEVID_LOOPBACK_TOKEN;
    else process.env.SYNEVID_LOOPBACK_TOKEN = savedToken;
    if (savedTokenFile === undefined) delete process.env.SYNEVID_MCP_TOKEN_FILE;
    else process.env.SYNEVID_MCP_TOKEN_FILE = savedTokenFile;
    fs.rmSync(path.dirname(tokenFile), { recursive: true, force: true });
  }
});

async function withDaemonFetch(handler, callback) {
  const originalFetch = globalThis.fetch;
  globalThis.fetch = async (url, init = {}) => {
    const request = new Request(url, init);
    const body = request.method === 'POST' ? await request.text() : '';
    const result = await handler(new URL(url), request, body);
    return new Response(JSON.stringify(result), {
      status: 200,
      headers: { 'content-type': 'application/json' },
    });
  };
  try {
    return await callback();
  } finally {
    globalThis.fetch = originalFetch;
  }
}

// Pin tests to the current workspace build when present: resolver order
// otherwise prefers a possibly stale ~/.cargo/bin install, which would
// validate old behavior instead of the code under test.
const WORKSPACE_DEBUG_BIN = path.resolve(
  __dirname,
  '../../../target/debug',
  process.platform === 'win32' ? 'autopsy.exe' : 'autopsy'
);
try {
  const fsSync = await import('node:fs');
  if (!process.env.AUTOPSY_BIN && fsSync.existsSync(WORKSPACE_DEBUG_BIN)) {
    process.env.AUTOPSY_BIN = WORKSPACE_DEBUG_BIN;
  }
} catch {
  // fall through to default resolution
}

// These tests exercise the MCP adapter's independent CLI mode. Keep it explicit:
// the default remains daemon-authoritative and is covered by the live-daemon tests.
const runAutopsy = (subcommand, args = [], options = {}) =>
  runAutopsyCommand(subcommand, args, { ...options, offline: true });

test('CLI runner resolves valid autopsy binary', () => {
  const binary = resolveAutopsyBinary();
  assert.ok(binary, 'Autopsy binary path must not be empty');
});

test('CLI runner honors the configured installed binary when no workspace pin is active', () => {
  const tmpHome = fs.mkdtempSync(path.join(os.tmpdir(), 'synevid-home-'));
  const localBin = path.join(
    tmpHome,
    '.local',
    'bin',
    process.platform === 'win32' ? 'autopsy.exe' : 'autopsy'
  );
  const savedBin = process.env.AUTOPSY_BIN;
  const savedHome = process.env.HOME;
  try {
    fs.mkdirSync(path.dirname(localBin), { recursive: true });
    fs.writeFileSync(localBin, '#!/bin/sh\n');
    delete process.env.AUTOPSY_BIN;
    process.env.HOME = tmpHome;
    assert.equal(resolveAutopsyBinary(), localBin);
  } finally {
    if (savedBin === undefined) delete process.env.AUTOPSY_BIN;
    else process.env.AUTOPSY_BIN = savedBin;
    if (savedHome === undefined) delete process.env.HOME;
    else process.env.HOME = savedHome;
    fs.rmSync(tmpHome, { recursive: true, force: true });
  }
});

test('runAutopsy executes baseline command on repo-api deterministically', async () => {
  const result = await runAutopsy('baseline', [], { repoRoot: REPO_API_ROOT });
  assert.equal(result.success, true);
  assert.equal(result.exitCode, 0);
  assert.ok(result.data, 'Output data should not be null');
  assert.ok(result.data.result_digest, 'Output data must contain result_digest');
  assert.equal(typeof result.data.result_digest, 'string');
  assert.ok(result.data.snapshots && result.data.snapshots.length > 0, 'Must contain snapshots');
});

test('runAutopsy executes impact command on UserService', async () => {
  const result = await runAutopsy('impact', ['-s', 'UserService'], { repoRoot: REPO_API_ROOT });
  assert.equal(result.success, true);
  assert.equal(result.exitCode, 0);
  assert.ok(result.data.impact, 'Must contain impact structure');
  assert.ok(
    result.data.impact.impacted_entities.some((e) => e.includes('UserService')),
    'UserService must be in impacted entities'
  );
});

test('runAutopsy executes verify command on repo-api', async () => {
  const result = await runAutopsy('verify', [], { repoRoot: REPO_API_ROOT });
  assert.equal(result.success, true);
  assert.equal(result.exitCode, 0);
  assert.ok(result.data.coverage, 'Must contain coverage information');
  assert.equal(result.data.coverage.state, 'verified');
});

test('createAutopsyMcpServer registers all 11 tools and resources', () => {
  const server = createAutopsyMcpServer();
  assert.ok(server, 'McpServer instance must be created');

  const tools = Object.keys(server._registeredTools);
  assert.ok(tools.includes('autopsy_status'), 'Must register autopsy_status');
  assert.ok(tools.includes('autopsy_impact'), 'Must register autopsy_impact');
  assert.ok(tools.includes('autopsy_diff'), 'Must register autopsy_diff');
  assert.ok(tools.includes('autopsy_verify'), 'Must register autopsy_verify');
  assert.ok(tools.includes('autopsy_explain'), 'Must register autopsy_explain');
  assert.ok(tools.includes('autopsy_find'), 'Must register autopsy_find (Tier 1.1 symbol resolution)');
  for (const tool of [
    'autopsy_temporal',
    'autopsy_test_selection',
    'autopsy_contract_diff',
    'autopsy_distributed_blast_radius',
    'autopsy_session',
    'autopsy_git_status',
    'autopsy_git_galaxy',
    'autopsy_git_diff',
    'autopsy_git_bisect',
    'autopsy_git_commit',
    'autopsy_git_undo',
    'autopsy_simulate_edit',
    'autopsy_canvas_focus',
    'autopsy_git_time_travel',
    'autopsy_working_memory',
    'autopsy_analytics_report',
  ]) {
    assert.ok(tools.includes(tool), `Must register ${tool}`);
  }
  assert.equal(tools.length, 22, '5 mandatory + 4 Phase 4.2 + find + session + 6 Phase 3 Git tools + 4 Phase 4 tools + analytics report');

  const resources = Object.keys(server._registeredResources);
  const templates = Object.keys(server._registeredResourceTemplates || {});
  assert.ok(
    resources.includes('autopsy://graph') ||
      templates.includes('autopsy_graph'),
    'Must register the autopsy://graph resource (template or fixed URI)'
  );

  assert.ok(templates.includes('autopsy_graph_symbols'), 'Must register paginated symbols template');
  assert.ok(templates.includes('autopsy_graph_edges'), 'Must register paginated edges template');
  assert.ok(templates.includes('autopsy_graph_map'), 'Must register the bounded code-map template (Tier 1.3)');
  assert.ok(
    templates.includes('autopsy_workspace'),
    'Must register the Tier 2.3 workspace registry resource'
  );
  assert.ok(
    templates.includes('autopsy_runs_latest'),
    'Must register the Tier 3.7 latest forensic trajectory report resource'
  );
  assert.ok(
    resources.includes('autopsy://tools'),
    'Must register the Tier 3.1 toolspec resource as a fixed URI (autopsy://tools)'
  );
});

test('autopsy://tools resource serves the deterministic toolspec (Tier 3.1)', async () => {
  const server = createAutopsyMcpServer();
  const resource = server._registeredResources['autopsy://tools'];
  assert.ok(resource, 'the toolspec resource must be registered at its documented URI');
  const read = async () => resource.readCallback(new URL('autopsy://tools'));
  const first = await read();
  const second = await read();
  const text = first.contents[0].text;
  assert.equal(second.contents[0].text, text, 'two reads must be byte-identical');
  const spec = JSON.parse(text);
  assert.equal(spec.format_version, '0.0.1');
  assert.ok(Array.isArray(spec.tools) && spec.tools.length >= 22, 'every subcommand is listed');
  assert.ok(spec.exit_codes, 'the exit-code contract is present');
  assert.ok(spec.feedback, 'the feedback channel is documented');
  assert.ok(spec.envelope, 'the evidence envelope is documented');
});

// ---------------------------------------------------------------------------------------
// Tier 2 — adapter languages, repair advice, session receipts, workspace registry
// ---------------------------------------------------------------------------------------

test('repairAdviceFromStderr parses the engine error advice exactly', () => {
  const stderr = [
    'Error: Analysis error: snapshot \'x\' not stored; capture one with `autopsy baseline --persist`',
    'what_failed: analysis_snapshot_missing',
    'why: the referenced snapshot is not present in the storage engine',
    'next_action: capture one first: run `autopsy baseline --persist` and reuse its snapshot id',
  ].join('\n');
  const advice = repairAdviceFromStderr(stderr);
  assert.ok(advice, 'the markers must parse');
  assert.equal(advice.what_failed, 'analysis_snapshot_missing');
  assert.match(advice.next_action, /baseline --persist/);
});

test('repairAdviceFromStderr stays null when the engine produced evidence, not an error', () => {
  // An exit-2 policy failure with a report carries no advice markers.
  assert.equal(repairAdviceFromStderr('{"coverage": "verified"}\n'), null);
  assert.equal(repairAdviceFromStderr(''), null);
});

test('evidenceEnvelope attaches engine repair advice on failure and nothing on pass', async () => {
  const empty = await runAutopsy('find', ['   '], {
    repoRoot: path.resolve(__dirname, '../../../benchmarks/corpus/repo-api'),
  });
  assert.equal(empty.exitCode, 3, 'a blank pattern is a caller error at exit 3');
  const envelope = evidenceEnvelope('find', empty);
  assert.ok(envelope.repair, 'a failure with engine markers must carry repair advice');
  assert.equal(envelope.repair.what_failed, 'analysis_empty_input');
  assert.ok(envelope.repair.why);
  assert.ok(envelope.repair.next_action);

  const refused = refusedEnvelope('explain', 'missing target', 'pass a target');
  assert.equal(refused.verdict, 'ERROR');
  assert.equal(refused.coverage_state, 'error');
  assert.equal(refused.repair.next_action, 'pass a target');
  assert.equal(refused.repair.what_failed, 'input_refused');
});

test('resolveAgainstRepoRoot resolves relative paths deterministically', () => {
  assert.equal(
    resolveAgainstRepoRoot('specs/checkout.json', '/work/app'),
    '/work/app/specs/checkout.json'
  );
  assert.equal(
    resolveAgainstRepoRoot('/abs/trace.json', '/work/app'),
    '/abs/trace.json',
    'absolute paths stay untouched'
  );
});

test('pinningFlags covers the Tier 2.4 browse family with --snapshot-id', () => {
  for (const subcommand of ['symbols', 'edges', 'find', 'map']) {
    assert.deepEqual(pinningFlags(subcommand, 'abc123'), [
      '--snapshot-id',
      'abc123',
    ], `${subcommand} must pin`);
  }
  assert.deepEqual(pinningFlags('session', 'abc123'), [], 'sessions do not take pin flags');
});

test('browse pinning reads a stored snapshot end to end', async () => {
  const repoRoot = REPO_API_ROOT;
  const stored = await runAutopsy('baseline', ['--persist'], { repoRoot });
  assert.equal(stored.exitCode, 0, 'baseline must persist');
  const snapshotId = stored.data?.snapshots?.[0]?.snapshot_id;
  assert.ok(snapshotId, 'a stored snapshot id must exist');

  const pinned = await runAutopsy('symbols', ['--snapshot-id', snapshotId], { repoRoot });
  assert.equal(pinned.exitCode, 0, 'pinned browse must succeed');
  assert.ok(Array.isArray(pinned.data.symbols));

  const badPin = await runAutopsy('symbols', ['--snapshot-id', 'not-a-snapshot'], { repoRoot });
  assert.equal(badPin.exitCode, 3, 'an unknown pin is an analysis error, not a silent reparse');
  const envelope = evidenceEnvelope('symbols', badPin);
  assert.ok(envelope.repair, 'the pinned miss carries repair advice');
  assert.match(envelope.repair.next_action, /baseline --persist/);
});

test('autopsy_session runs the full repair-loop receipt lifecycle', async () => {
  const sessionRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'synevid-session-'));
  try {
    const start = await runAutopsy('session', ['start'], { repoRoot: sessionRoot });
    assert.equal(start.exitCode, 0, 'session start');
    const sessionId = start.data.session_id;
    assert.ok(sessionId, 'the session id is the receipt anchor');

    const record = await runAutopsy(
      'session',
      [
        'record',
        '--session-id', sessionId,
        '--exit-code', '2',
        '--note', 'breaking change flagged',
        '--',
        'verify',
        '--strict',
      ],
      { repoRoot: sessionRoot }
    );
    assert.equal(record.exitCode, 0, 'recording is a store write, not a verdict');

    const close = await runAutopsy('session', ['close', '--session-id', sessionId], {
      repoRoot: sessionRoot,
    });
    assert.equal(close.exitCode, 2, 'the close mirrors the failing evidence exit code');
    assert.equal(close.data.verdict, 'fail');
    assert.equal(close.data.evidence_step, 'verify');
    assert.equal(close.data.evidence_exit_code, 2);
    assert.equal(close.data.steps, 1);

    const reclosed = await runAutopsy('session', ['close', '--session-id', sessionId], {
      repoRoot: sessionRoot,
    });
    assert.equal(reclosed.exitCode, 3, 'a closed receipt is final');
    assert.ok(reclosed.data?.error || reclosed.rawStderr, 'the second close refuses honestly');
  } finally {
    fs.rmSync(sessionRoot, { recursive: true, force: true });
  }
});

test('autopsy_session schema exposes the lifecycle actions honestly', () => {
  const server = createAutopsyMcpServer();
  const tool = server._registeredTools.autopsy_session;
  assert.ok(tool, 'the session tool must be registered');
  const shape = tool.inputSchema.shape;
  assert.ok(shape.action, 'the action enum must be in the schema');
  const values =
    shape.action.options ??
    shape.action._def?.values ??
    shape.action._def?.checks?.[0]?.values;
  assert.deepEqual([...values], ['start', 'record', 'close', 'report', 'show', 'list']);
});

// ---------------------------------------------------------------------------------------
// Tier 1 — agent-experience surface (find, map, envelope, pinning, compaction)
// ---------------------------------------------------------------------------------------

test('runAutopsy find resolves a partial name the way an agent asks', async () => {
  const result = await runAutopsy('find', ['userservice', '--name-only'], { repoRoot: REPO_API_ROOT });
  assert.equal(result.success, true);
  assert.equal(result.exitCode, 0);
  assert.equal(result.data.total >= 1, true, 'the corpus UserService must resolve');
  assert.equal(
    result.data.symbols.some((sym) => /userservice/i.test(sym.qualified_name)),
    true,
    'a case-insensitive partial name resolves the symbol'
  );
  const hit = result.data.symbols[0];
  assert.ok(hit.stable_id, 'every hit carries the exact identity impact -s needs');
  assert.ok(hit.qualified_name);
});

test('runAutopsy find is deterministic and paginates', async () => {
  const first = await runAutopsy('find', ['a', '--limit', '2', '--offset', '0'], { repoRoot: REPO_API_ROOT });
  const second = await runAutopsy('find', ['a', '--limit', '2', '--offset', '2'], { repoRoot: REPO_API_ROOT });
  assert.equal(first.data.total, second.data.total, 'total is the population, not the page');
  const ids1 = new Set(first.data.symbols.map((sym) => sym.stable_id));
  for (const sym of second.data.symbols) {
    assert.ok(!ids1.has(sym.stable_id), 'find pages must not overlap');
  }
  const rerun = await runAutopsy('find', ['a', '--limit', '2', '--offset', '0'], { repoRoot: REPO_API_ROOT });
  assert.deepEqual(rerun.data.symbols, first.data.symbols, 'byte-identical rerun');
});

test('runAutopsy find refuses an empty pattern with exit 3, not an empty success', async () => {
  const result = await runAutopsy('find', ['   '], { repoRoot: REPO_API_ROOT });
  assert.equal(result.exitCode, 3, 'a blank pattern is a caller bug');
  assert.equal(result.success, false);
  const envelope = evidenceEnvelope('find', result);
  assert.equal(envelope.verdict, 'ERROR', 'the refusal is stated in the envelope');
  assert.equal(envelope.coverage_state, 'error');
});

test('runAutopsy map returns a bounded, deterministic whole-graph projection', async () => {
  const first = await runAutopsy('map', ['--top', '3'], { repoRoot: REPO_API_ROOT });
  assert.equal(first.success, true);
  assert.equal(first.data.symbols_total > 0, true, 'the corpus has symbols to map');
  assert.ok(first.data.kind_counts, 'kind counts are the map');
  assert.ok(first.data.package_counts, 'package counts are the map');
  assert.equal(first.data.top_symbols.length <= 3, true, 'top is bounded');
  const top = first.data.top_symbols;
  assert.equal(
    top.every((n, i) => i === 0 || top[i - 1].degree >= n.degree),
    true,
    'the top list ranks by degree descending'
  );
  const second = await runAutopsy('map', ['--top', '3'], { repoRoot: REPO_API_ROOT });
  assert.deepEqual(second.data, first.data, 'byte-identical rerun');
});

test('runAutopsy map scope narrows counts and states the scope', async () => {
  const every = await runAutopsy('map', [], { repoRoot: REPO_API_ROOT });
  const scoped = await runAutopsy('map', ['--under', 'src/components'], { repoRoot: REPO_API_ROOT });
  assert.equal(scoped.data.under, 'src/components', 'a scoped map states its scope');
  assert.equal(
    scoped.data.symbols_total <= every.data.symbols_total,
    true,
    'a scoped population is a subset'
  );
});

test('mandatory tools speak the shared evidence envelope', async () => {
  const impact = await runAutopsy('impact', ['-s', 'UserService'], { repoRoot: REPO_API_ROOT });
  const envel = evidenceEnvelope('impact', impact);
  assert.equal(envel.command_id, 'impact');
  assert.equal(envel.verdict, 'PASS');
  assert.ok(envel.payload.impact, 'the report rides inside the envelope');
});

test('pinningFlags map each subcommand to its stored-snapshot flag', () => {
  assert.deepEqual(pinningFlags('impact', 'snap-1'), ['--snapshot-id', 'snap-1']);
  assert.deepEqual(pinningFlags('diff', 'snap-1'), ['--before', 'snap-1']);
  assert.deepEqual(pinningFlags('verify', 'snap-1'), ['--baseline-id', 'snap-1']);
  assert.deepEqual(pinningFlags('baseline', 'snap-1'), ['--incremental', '--baseline-id', 'snap-1']);
  assert.deepEqual(pinningFlags('symbols', 'snap-1'), ['--snapshot-id', 'snap-1']);
  assert.deepEqual(pinningFlags('edges', 'snap-1'), ['--snapshot-id', 'snap-1']);
  assert.deepEqual(pinningFlags('find', 'snap-1'), ['--snapshot-id', 'snap-1']);
  assert.deepEqual(pinningFlags('map', 'snap-1'), ['--snapshot-id', 'snap-1']);
  assert.deepEqual(pinningFlags('session', 'snap-1'), [], 'bookkeeping takes no pin');
});

test('pinnedSnapshotId: explicit argument wins over AUTOPSY_SNAPSHOT', () => {
  const previous = process.env.AUTOPSY_SNAPSHOT;
  process.env.AUTOPSY_SNAPSHOT = 'env-snapshot';
  assert.equal(pinnedSnapshotId(), 'env-snapshot');
  assert.equal(pinnedSnapshotId('explicit'), 'explicit', 'the tool argument wins');
  assert.equal(
    pinnedSnapshotId('  '),
    'env-snapshot',
    'a blank argument is not an explicit choice: the session pin still applies'
  );
  delete process.env.AUTOPSY_SNAPSHOT;
  assert.equal(pinnedSnapshotId('  '), undefined, 'with no pin anywhere, there is no pin');
  assert.equal(pinnedSnapshotId('  '), pinnedSnapshotId(), 'blank and absent resolve identically');
  if (previous === undefined) {
    delete process.env.AUTOPSY_SNAPSHOT;
  } else {
    process.env.AUTOPSY_SNAPSHOT = previous;
  }
});

test('resolveTimeoutMs honors AUTOPSY_TIMEOUT_MS and keeps 30s default', () => {
  const previous = process.env.AUTOPSY_TIMEOUT_MS;
  delete process.env.AUTOPSY_TIMEOUT_MS;
  assert.equal(resolveTimeoutMs(), 30_000);
  assert.equal(resolveTimeoutMs(45_000), 45_000, 'an explicit tool timeout wins');
  process.env.AUTOPSY_TIMEOUT_MS = '120000';
  assert.equal(resolveTimeoutMs(), 120_000);
  assert.equal(resolveTimeoutMs(45_000), 45_000);
  process.env.AUTOPSY_TIMEOUT_MS = 'not-a-number';
  assert.equal(resolveTimeoutMs(), 30_000, 'a garbage env value is ignored, not trusted');
  process.env.AUTOPSY_TIMEOUT_MS = '0';
  assert.equal(resolveTimeoutMs(), 30_000, 'a zero timeout is no timeout');
  if (previous === undefined) {
    delete process.env.AUTOPSY_TIMEOUT_MS;
  } else {
    process.env.AUTOPSY_TIMEOUT_MS = previous;
  }
});

test('resolveMaxBufferBytes honors AUTOPSY_MAX_BUFFER_BYTES and keeps 20MB default', () => {
  const previous = process.env.AUTOPSY_MAX_BUFFER_BYTES;
  delete process.env.AUTOPSY_MAX_BUFFER_BYTES;
  assert.equal(resolveMaxBufferBytes(), 20 * 1024 * 1024);
  assert.equal(resolveMaxBufferBytes(1024), 1024, 'an explicit maxBuffer wins');
  process.env.AUTOPSY_MAX_BUFFER_BYTES = '1048576';
  assert.equal(resolveMaxBufferBytes(), 1048576);
  process.env.AUTOPSY_MAX_BUFFER_BYTES = 'not-a-number';
  assert.equal(resolveMaxBufferBytes(), 20 * 1024 * 1024, 'a garbage env value is ignored, not trusted');
  process.env.AUTOPSY_MAX_BUFFER_BYTES = '0';
  assert.equal(resolveMaxBufferBytes(), 20 * 1024 * 1024, 'a zero maxBuffer is no maxBuffer');
  if (previous === undefined) {
    delete process.env.AUTOPSY_MAX_BUFFER_BYTES;
  } else {
    process.env.AUTOPSY_MAX_BUFFER_BYTES = previous;
  }
});
test('snapshot pinning reuses a stored baseline: N impact calls, one parse', async () => {
  // Build the stored state once.
  const baseline = await runAutopsy('baseline', [], { repoRoot: REPO_API_ROOT });
  assert.equal(baseline.exitCode, 0);
  const snapshotId = baseline.data.snapshots[0].snapshot_id;

  const unpinned = await runAutopsy('impact', ['-s', 'UserService'], { repoRoot: REPO_API_ROOT });
  const pinned = await runAutopsy('impact', ['-s', 'UserService'], {
    repoRoot: REPO_API_ROOT,
    snapshotId,
  });
  assert.equal(pinned.exitCode, 0);
  assert.deepEqual(
    pinned.data.impact,
    unpinned.data.impact,
    'a pinned analysis must be the byte-identical answer of the worktree analysis at the same revision'
  );

  // Unknown snapshot IDs refuse loudly rather than silently re-parsing the worktree.
  const ghost = await runAutopsy('impact', ['-s', 'UserService'], {
    repoRoot: REPO_API_ROOT,
    snapshotId: '00000000-ghost',
  });
  assert.equal(ghost.exitCode, 3, 'unresolvable pin is an analysis error, not one that lies');
  assert.equal(ghost.success, false);
});

test('compact keeps counts and verdicts exact while naming the residual', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'autopsy-mcp-compact-'));
  const head = 'openapi: 3.2.1\ninfo:\n  title: shop\n  version: 1.0.0\npaths:\n';
  const routes = ['  /a:\n', '  /b:\n', '  /c:\n', '  /d:\n', '  /e:\n']
    .map((p) => p + "    get:\n      responses:\n        '200':\n          description: ok\n")
    .join('');
  // Removing /a /b /c /d /e gives five breaking changes — comfortably above top_k 2.
  const from = writeFile('from.yaml', head + routes, dir);
  const to = writeFile('to.yaml', head, dir);
  const full = await runAutopsy('contract-dist', [from, to, '--protocol', 'openapi'], { repoRoot: dir });
  assert.equal(full.exitCode, 2);
  const compact = await runAutopsy(
    'contract-dist',
    [from, to, '--protocol', 'openapi', '--compact', '--top-k', '2'],
    { repoRoot: dir }
  );
  assert.equal(compact.exitCode, 2, 'compaction must not move the verdict');
  assert.equal(compact.data.verdict, 'breaking');
  assert.equal(compact.data.compact, true, 'a compacted view is labelled');
  const primary = Array.isArray(compact.data.changes) ? 'changes' : null;
  assert.notEqual(primary, null, 'the change list is the primary list of the report');
  if (primary) {
    assert.equal(compact.data[primary].length, 2, 'the slice honors top_k');
    assert.equal(compact.data[`${primary}_omitted`], 3, 'the residual is named: 5 changes - 2 shown');
    assert.equal(Array.isArray(full.data.changes) && full.data.changes.length, 5);
  }
});

test('runAutopsy paginates symbols deterministically', async () => {
  const page1 = await runAutopsy('symbols', ['--limit', '2', '--offset', '0'], { repoRoot: REPO_API_ROOT });
  assert.equal(page1.success, true);
  assert.equal(page1.exitCode, 0);
  assert.ok(Array.isArray(page1.data.symbols), 'Must contain symbols array');
  assert.ok(page1.data.total >= page1.data.symbols.length, 'Total must bound page');
  assert.equal(page1.data.limit, 2);
  assert.equal(page1.data.offset, 0);

  const page2 = await runAutopsy('symbols', ['--limit', '2', '--offset', '2'], { repoRoot: REPO_API_ROOT });
  const ids1 = new Set(page1.data.symbols.map((s) => s.stable_id));
  for (const s of page2.data.symbols) {
    assert.ok(!ids1.has(s.stable_id), 'Pages must not overlap');
  }
  // Deterministic rerun: identical bytes, identical order.
  const rerun = await runAutopsy('symbols', ['--limit', '2', '--offset', '0'], { repoRoot: REPO_API_ROOT });
  assert.deepEqual(rerun.data.symbols, page1.data.symbols);
});

test('runAutopsy browses 1-hop edges for a symbol', async () => {
  const syms = await runAutopsy('symbols', ['--limit', '1', '--kind', 'method'], { repoRoot: REPO_API_ROOT });
  assert.ok(syms.data.symbols.length > 0, 'Corpus must contain a method symbol');
  const seed = syms.data.symbols[0].stable_id;
  const result = await runAutopsy('edges', ['--source', seed, '--limit', '50'], { repoRoot: REPO_API_ROOT });
  assert.equal(result.success, true);
  assert.equal(result.exitCode, 0);
  assert.ok(Array.isArray(result.data.edges), 'Must contain edges array');
  assert.equal(result.data.source, seed);
});

test('runAutopsy rejects unknown edge-browse symbols explicitly', async () => {
  const result = await runAutopsy('edges', ['--source', 'no-such-symbol'], { repoRoot: REPO_API_ROOT });
  assert.equal(result.success, false, 'Unknown symbols must fail, never return empty success');
});

// ---------------------------------------------------------------------------------------
// Phase 4.2 evidence tools (Step 45)
//
// The interesting assertions are the exit codes. An engine that refuses to hand back an
// actionable answer says so with `4`, and a tool layer that turned that into a transport
// error would hide the refusal behind a stack trace.
// ---------------------------------------------------------------------------------------

function writeFile(relative, content, root) {
  const full = path.join(root, relative);
  fs.mkdirSync(path.dirname(full), { recursive: true });
  fs.writeFileSync(full, content);
  return full;
}

/** A two-component catalog whose relationship fields use **bare names**, as real ones do. */
function catalogFixture() {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'autopsy-mcp-catalog-'));
  writeFile(
    'components/checkout/catalog-info.yaml',
    'apiVersion: backstage.io/v1alpha1\nkind: Component\nmetadata:\n  name: checkout\nspec:\n  type: service\n  lifecycle: production\n  owner: team-x\n',
    root
  );
  writeFile(
    'components/cart/catalog-info.yaml',
    'apiVersion: backstage.io/v1alpha1\nkind: Component\nmetadata:\n  name: cart\nspec:\n  type: service\n  lifecycle: production\n  owner: team-x\n',
    root
  );
  return root;
}

test('evidenceEnvelope keeps coverage refusal and policy-failure states distinct', () => {
  const refused = evidenceEnvelope('temporal', {
    success: true,
    exitCode: 4,
    data: { stats: { total: 3 } },
    rawStdout: '',
    rawStderr: '',
  });
  assert.equal(refused.verdict, 'UNKNOWN');
  assert.equal(refused.coverage_state, 'unknown');
  assert.deepEqual(refused.payload.stats, { total: 3 }, 'the evidence is still returned');

  const ok = evidenceEnvelope('cochange', {
    success: true,
    exitCode: 0,
    data: null,
    rawStdout: '',
    rawStderr: '',
  });
  assert.equal(ok.verdict, 'UNKNOWN', 'missing coverage cannot be presented as a pass');

  const policy = evidenceEnvelope('contract-dist', {
    success: true,
    exitCode: 2,
    data: { verdict: 'breaking' },
    rawStdout: '',
    rawStderr: '',
  });
  assert.equal(policy.verdict, 'FAIL', 'a breaking change is a policy gate, not a success');
});

test('runAutopsy blast-radius joins a bare owner name to the team group', async () => {
  const root = catalogFixture();
  const result = await runAutopsy('blast-radius', ['component:default/checkout', '--root', root], {
    repoRoot: root,
  });
  assert.equal(result.exitCode, 0);
  assert.equal(result.success, true);
  const radius = result.data.blast_radius;
  assert.deepEqual(radius.owners, ['group:default/team-x'], 'a bare owner name is a group');
  assert.equal(radius.owner_is_team, true);
  assert.ok(
    radius.co_owned_components.includes('component:default/cart'),
    'the same team owns cart, and that join is the point of the tool'
  );
  assert.ok(
    result.data.catalog.entities.length >= 2,
    'the catalog the radius was computed from travels with it'
  );
});

test('runAutopsy treats exit 4 as evidence rather than a transport error', async () => {
  const root = catalogFixture();
  const result = await runAutopsy('blast-radius', ['component:default/ghost', '--root', root], {
    repoRoot: root,
  });
  assert.equal(result.exitCode, 4, 'an absent component is a refusal to answer');
  assert.equal(result.success, true, 'the analysis did not fail — it declined to be actionable');
  assert.equal(result.data.blast_radius.found, false);
  assert.equal(result.data.blast_radius.coverage, 'unknown');
});

test('runAutopsy contract-dist exits 2 on a breaking change and still returns the diff', async () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'autopsy-mcp-contract-'));
  const head = 'openapi: 3.2.1\ninfo:\n  title: shop\n  version: 1.0.0\npaths:\n';
  const pay = "  /pay:\n    get:\n      responses:\n        '200':\n          description: ok\n";
  const refund = "  /refund:\n    get:\n      responses:\n        '200':\n          description: ok\n";
  const from = writeFile('from.yaml', head + pay + refund, dir);
  const to = writeFile('to.yaml', head + pay, dir);

  const result = await runAutopsy('contract-dist', [from, to, '--protocol', 'openapi'], {
    repoRoot: dir,
  });
  assert.equal(result.exitCode, 2, 'a removed endpoint is a policy failure');
  assert.equal(result.success, true, 'and it is still a successful analysis');
  assert.equal(result.data.verdict, 'breaking');
});

test('runAutopsy temporal replays the history of this workspace', async () => {
  // Skip in CI where git history may be incomplete (fetch-depth: 0 should work but
  // some commits may be missing due to pruning or shallow submodule clones)
  if (process.env.CI === 'true' || process.env.GITHUB_ACTIONS === 'true') {
    console.log('Skipping temporal test in CI due to potential incomplete git history');
    return;
  }
  const repoRoot = path.resolve(__dirname, '../../..');
  const result = await runAutopsy('temporal', ['--max-commits', '100000'], { repoRoot, timeoutMs: 90000 });
  assert.equal(result.exitCode, 0, result.rawStderr);
  assert.ok(result.data.stats.total > 0, 'the workspace has history to replay');
  assert.ok(Array.isArray(result.data.journal), 'the journal projection is embedded verbatim');
  assert.ok(
    result.data.notes.some((note) => note.includes('not which symbols')),
    'the extractor granularity is stated in the machine-readable output'
  );
});

test('runAutopsy lineage traces file identity between two revisions', async () => {
  // Skip in CI where git history may be incomplete or lineage processing exceeds CI timeout
  if (process.env.CI === 'true' || process.env.GITHUB_ACTIONS === 'true') {
    console.log('Skipping lineage test in CI due to git history processing time');
    return;
  }
  const repoRoot = path.resolve(__dirname, '../../..');
  const result = await runAutopsy('lineage', ['--from', 'HEAD~2', '--to', 'HEAD'], { repoRoot });
  assert.equal(result.exitCode, 0, result.rawStderr);
  assert.ok(
    ['verified', 'partial'].includes(result.data.coverage),
    'coverage is stated, never guessed'
  );
  assert.match(result.data.from.resolved, /^[0-9a-f]{40}$/);
  assert.match(result.data.to.resolved, /^[0-9a-f]{40}$/);
  assert.ok(Array.isArray(result.data.events), 'events are the answer');
  assert.equal(typeof result.data.summary.total, 'number');
  assert.equal(result.data.summary.total, result.data.events.length);
  for (const event of result.data.events) {
    if (event.coverage === 'partial') {
      assert.ok(event.ambiguity, 'a partial event must say why it could not verify');
    }
  }
});

test('the lineage bound is a stated lower bound, and strict refuses it', async () => {
  const repoRoot = path.resolve(__dirname, '../../..');
  const result = await runAutopsy(
    'lineage',
    ['--from', 'HEAD~2', '--to', 'HEAD', '--max-files', '1', '--strict'],
    { repoRoot }
  );
  assert.equal(result.exitCode, 4, 'a bounded identity answer is not actionable under strict');
  assert.equal(result.success, true, 'a refusal is still successful transport');
  assert.equal(evidenceEnvelope('lineage', result).verdict, 'UNKNOWN');
  assert.equal(result.data.coverage, 'partial');
  assert.ok(
    result.data.notes.some((note) => note.includes('lower bound')),
    'the machine-readable output must say the event set is a lower bound'
  );
});

test('runAutopsy test-select reports a partial selection rather than a guess', async () => {
  const result = await runAutopsy('test-select', ['--changed', 'src/user.ts'], {
    repoRoot: REPO_API_ROOT,
  });
  assert.equal(result.exitCode, 0);
  assert.equal(result.data.coverage, 'partial', 'a file-level change set cannot be verified');
  assert.ok(result.data.digest, 'the plan is digested');
  assert.equal(result.data.fallback.kind, 'none');
});

// Phase 4 Tools Integration
test('autopsy_simulate_edit simulates in-flight edits within envelope', async () => {
  const server = createAutopsyMcpServer();
  const tool = server._registeredTools['autopsy_simulate_edit'];
  assert.ok(tool, 'autopsy_simulate_edit must be registered');
  const res = await withDaemonFetch(async (url, request, body) => {
    assert.equal(url.pathname, '/api/v1/simulate/edit');
    assert.equal(request.method, 'POST');
    const payload = JSON.parse(body);
    assert.equal(payload.session_id, 'sess_mcp_phase4');
    return {
      verdict: 'PASS',
      coverage_state: 'verified',
      file_path: payload.file_path,
      damaged_callers: [],
      syntax_errors: [],
      computation_latency_ms: 3,
    };
  }, () => tool.handler({
    file_path: 'src/PaymentService.ts',
    unsaved_buffer: 'export function chargeCard() { return true; }',
    repo_root: REPO_API_ROOT,
    session_id: 'sess_mcp_phase4',
  }));
  assert.ok(res.content && res.content[0].text);
  const parsed = JSON.parse(res.content[0].text);
  assert.equal(parsed.command_id, 'simulate-edit');
  assert.equal(parsed.verdict, 'PASS');
});

test('autopsy_canvas_focus broadcasts canvas focus envelope', async () => {
  const server = createAutopsyMcpServer();
  const tool = server._registeredTools['autopsy_canvas_focus'];
  assert.ok(tool, 'autopsy_canvas_focus must be registered');
  const res = await withDaemonFetch(async (url, request, body) => {
    assert.equal(url.pathname, '/api/v1/forensics/event');
    assert.equal(request.method, 'POST');
    const payload = JSON.parse(body);
    assert.equal(payload.event_type, 'canvas_focus');
    assert.equal(payload.session_id, 'sess_mcp_phase4');
    return { status: 'RECORDED', event_seq: 19 };
  }, () => tool.handler({
    symbol: 'UserService',
    annotation: 'AI Inspecting UserService',
    zoom_level: 1.5,
    session_id: 'sess_mcp_phase4',
  }));
  assert.ok(res.content && res.content[0].text);
  const parsed = JSON.parse(res.content[0].text);
  assert.equal(parsed.command_id, 'canvas-focus');
  assert.equal(parsed.payload.symbol, 'UserService');
  assert.equal(parsed.payload.trajectory_persisted, true);
});

test('autopsy_impact and autopsy_verify persist trajectory events and publish live activity', async () => {
  const server = createAutopsyMcpServer();
  const impact = server._registeredTools.autopsy_impact;
  const verify = server._registeredTools.autopsy_verify;
  assert.ok(impact, 'autopsy_impact must be registered');
  assert.ok(verify, 'autopsy_verify must be registered');
  const seen = [];
  const responses = await withDaemonFetch(async (url, request, body) => {
    if (url.pathname === '/api/v1/runtime/connect') {
      assert.equal(request.method, 'POST');
      return { status: 'connected', lease_id: 'lease_test' };
    }
    assert.equal(request.method, url.pathname === '/api/impact' || url.pathname === '/api/verify' ? 'GET' : 'POST');
    if (url.pathname === '/api/impact') {
      return { status: 'VERIFIED', verdict: 'PASS', coverage_state: 'verified', repo_id: 'repo-test', impact: { impacted_entities: ['seed'] } };
    }
    if (url.pathname === '/api/verify') {
      return { status: 'VERIFIED', verdict: 'PASS', coverage_state: 'verified', repo_id: 'repo-test' };
    }
    const payload = JSON.parse(body);
    seen.push({ path: url.pathname, payload });
    if (url.pathname === '/api/v1/live/broadcast') return { success: true, seq_id: seen.length };
    assert.equal(url.pathname, '/api/v1/forensics/event');
    return { status: 'RECORDED', event_seq: seen.length };
  }, async () => ({
    impact: await impact.handler({
      symbol: 'UserService',
      repo_root: REPO_API_ROOT,
      session_id: 'sess_mcp_analysis',
    }),
    verify: await verify.handler({
      repo_root: REPO_API_ROOT,
      session_id: 'sess_mcp_analysis',
    }),
  }));

  const impactReport = JSON.parse(responses.impact.content[0].text);
  const verifyReport = JSON.parse(responses.verify.content[0].text);
  assert.equal(impactReport.trajectory.trajectory_persisted, true);
  assert.equal(verifyReport.trajectory.trajectory_persisted, true);
  assert.deepEqual(
    seen.filter((entry) => entry.path === '/api/v1/forensics/event').map((entry) => entry.payload.event_type),
    ['impact_queried', 'verify_run']
  );
  assert.equal(
    seen.filter((entry) => entry.path === '/api/v1/live/broadcast').length,
    2,
    'each analysis publishes an active live-canvas signal'
  );
});

test('autopsy_working_memory returns zero-waste compact receipt', async () => {
  const server = createAutopsyMcpServer();
  const tool = server._registeredTools['autopsy_working_memory'];
  assert.ok(tool, 'autopsy_working_memory must be registered');
  const res = await withDaemonFetch(async (url, request, body) => {
    assert.equal(url.pathname, '/api/v1/ai/cache/query');
    assert.equal(request.method, 'POST');
    const payload = JSON.parse(body);
    assert.equal(payload.session_id, 'sess_test_1');
    assert.equal(payload.query_kind, 'callers');
    return {
      status: 'UNCHANGED_SINCE_PREVIOUS_STEP',
      receipt_token: 'rcpt_real',
      tokens_saved: 41,
    };
  }, () => tool.handler({
    session_id: 'sess_test_1',
    symbol: 'chargeCard',
    query_kind: 'callers',
  }));
  assert.ok(res.content && res.content[0].text);
  const parsed = JSON.parse(res.content[0].text);
  assert.equal(parsed.command_id, 'ai-working-memory');
  assert.equal(parsed.payload.receipt_token, 'rcpt_real');
  assert.equal(parsed.payload.tokens_saved, 41);
});

test('Phase 4 MCP tools refuse daemon outages instead of fabricating PASS/cache hits', async () => {
  const server = createAutopsyMcpServer();
  const simulate = server._registeredTools['autopsy_simulate_edit'];
  const memory = server._registeredTools['autopsy_working_memory'];
  const result = await withDaemonFetch(async () => {
    throw new Error('daemon offline');
  }, async () => ({
    simulate: await simulate.handler({ file_path: 'src/x.ts', unsaved_buffer: 'export const x = 1;' }),
    memory: await memory.handler({ session_id: 'sess_offline', symbol: 'x', query_kind: 'callers' }),
  }));
  assert.equal(JSON.parse(result.simulate.content[0].text).verdict, 'UNAVAILABLE');
  assert.equal(JSON.parse(result.memory.content[0].text).verdict, 'UNAVAILABLE');
});

test('Phase 10 budget resolution: explicit wins, env fallback, garbage ignored', () => {
  const saved = process.env.AUTOPSY_BUDGET_MS;
  try {
    delete process.env.AUTOPSY_BUDGET_MS;
    assert.equal(resolveBudgetMs(), null);
    assert.equal(resolveBudgetMs(50), 50);
    assert.equal(resolveBudgetMs(0), null);
    assert.equal(resolveBudgetMs(-5), null);
    process.env.AUTOPSY_BUDGET_MS = '25';
    assert.equal(resolveBudgetMs(), 25);
    assert.equal(resolveBudgetMs(50), 50);
    process.env.AUTOPSY_BUDGET_MS = 'garbage';
    assert.equal(resolveBudgetMs(), null);
  } finally {
    if (saved === undefined) delete process.env.AUTOPSY_BUDGET_MS;
    else process.env.AUTOPSY_BUDGET_MS = saved;
  }
});

test('Phase 10 budget exhaustion downgrades PASS to PARTIAL in the MCP envelope', () => {
  const exhausted = evidenceEnvelope('impact', {
    success: true,
    exitCode: 0,
    latencyMs: 120,
    budgetMs: 50,
    data: {
      verdict: 'PASS',
      coverage_state: 'verified',
      operation_id: 'op-1',
      result_digest: 'blake3:' + 'a'.repeat(64),
    },
    rawStdout: '',
    rawStderr: '',
  });
  assert.equal(exhausted.verdict, 'PARTIAL');
  assert.equal(exhausted.budget_exhausted, true);
  assert.equal(exhausted.budget_ms, 50);
  assert.equal(exhausted.latency_ms, 120);

  const within = evidenceEnvelope('impact', {
    success: true,
    exitCode: 0,
    latencyMs: 10,
    budgetMs: 50,
    data: {
      verdict: 'PASS',
      coverage_state: 'verified',
      operation_id: 'op-2',
      result_digest: 'blake3:' + 'b'.repeat(64),
      budget_ms: 50,
      budget_exhausted: false,
    },
    rawStdout: '',
    rawStderr: '',
  });
  assert.equal(within.verdict, 'PASS');
  assert.equal(within.budget_exhausted, false);

  const unbudgeted = evidenceEnvelope('impact', {
    success: true,
    exitCode: 0,
    latencyMs: 10,
    data: {
      verdict: 'PASS',
      coverage_state: 'verified',
      operation_id: 'op-3',
      result_digest: 'blake3:' + 'c'.repeat(64),
    },
    rawStdout: '',
    rawStderr: '',
  });
  assert.equal(unbudgeted.budget_ms, null);
  assert.equal(unbudgeted.budget_exhausted, false);
});

test('Phase 10 cancellation: MCP timeout kills a long command and reports failure, never PASS', async () => {
  const repoRoot = path.resolve(__dirname, '../../..');
  const result = await runAutopsy('temporal', ['--max-commits', '100000'], {
    repoRoot,
    timeoutMs: 50,
  });
  assert.equal(result.success, false, 'a timed-out/killed command must not report success');
  assert.notEqual(result.exitCode, 0);
});
