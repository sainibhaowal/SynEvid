// End-to-end agent-loop test through the MCP server (roadmap §6).
//
// This file is the TypeScript-side counterpart of the gate's proposed
// `e2e_agent_find_and_envelope.rs`: because the MCP server *is* a TypeScript
// process, the only way to exercise "through the MCP server" literally is to
// speak its wire protocol. These tests spawn `dist/index.js` over stdio and
// drive the loop an agent drives: discover tools -> resolve a partial name ->
// bounded impact -> passing verify, with every answer inside the one envelope.

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { callTool, freshWorkspaceCopy, startMcpServer, REPO_API_ROOT } from './mcp_stdio.js';

const SEED_STABLE_ID = 'src/services/userService.ts#method:UserService.createUser';

test('an explicitly offline agent loop reaches verify in exactly 3 MCP tool calls', async (t) => {
  const client = await startMcpServer();
  t.after(() => client.close());

  // Tool discovery: the surface an agent sees before doing anything.
  const listed = await client.request('tools/list');
  assert.equal(listed.tools.length, 22, '5 mandatory + 4 Phase-4.2 + find + session + 6 Phase-3 Git + 4 Phase-4 + analytics report');
  const names = listed.tools.map((tool) => tool.name);
  for (const expected of [
    'autopsy_status',
    'autopsy_impact',
    'autopsy_diff',
    'autopsy_verify',
    'autopsy_explain',
    'autopsy_find',
    'autopsy_session',
  ]) {
    assert.ok(names.includes(expected), `tools/list must include ${expected}`);
  }

  let toolCalls = 0;

  // Call 1 — resolve a partial, human-typed name to a stable id.
  toolCalls += 1;
  const find = await callTool(client, 'autopsy_find', {
    pattern: 'UserService.createUser',
    repo_root: REPO_API_ROOT,
    offline: true,
  });
  assert.equal(find.isError, false, find.text);
  assert.equal(find.envelope.command_id, 'find');
  assert.equal(find.envelope.verdict, 'UNKNOWN', 'missing explicit CLI coverage must not become PASS');
  assert.equal(find.envelope.coverage_state, 'unknown');
  assert.equal(find.envelope.payload.symbols[0].stable_id, SEED_STABLE_ID);

  // Call 2 — bounded blast radius from the resolved id.
  toolCalls += 1;
  const impact = await callTool(client, 'autopsy_impact', {
    symbol: SEED_STABLE_ID,
    repo_root: REPO_API_ROOT,
    offline: true,
  });
  assert.equal(impact.envelope.command_id, 'impact');
  assert.equal(impact.envelope.verdict, 'PASS');
  assert.ok(
    impact.envelope.payload.impact.impacted_entities.length >= 1,
    'the seed itself is part of its blast radius'
  );

  // Call 3 — the passing verification gate.
  toolCalls += 1;
  const verify = await callTool(client, 'autopsy_verify', { repo_root: REPO_API_ROOT, offline: true });
  assert.equal(verify.envelope.command_id, 'verify');
  assert.equal(verify.envelope.verdict, 'PASS');
  assert.equal(verify.envelope.coverage_state, 'verified');

  assert.equal(toolCalls, 3, 'find -> impact -> verify is the whole loop');
});

test('refusals stay inside the envelope with repair advice; no bare error JSON', async (t) => {
  const client = await startMcpServer();
  t.after(() => client.close());

  // Schema-level refusal: an empty pattern never reaches the engine; the tool
  // answers with a named validation message rather than bare error JSON.
  const invalid = await callTool(client, 'autopsy_find', { pattern: '', repo_root: REPO_API_ROOT });
  assert.equal(invalid.isError, true, 'schema violations are flagged on the tool result');
  assert.match(invalid.text, /autopsy_find/, 'the refusal names the tool');
  assert.match(invalid.text, /pattern/, 'the refusal names the offending argument');
  assert.throws(() => JSON.parse(invalid.text), 'validation answers are prose, not raw error objects');

  // Engine-level refusal: a ghost snapshot pin is enveloped at exit 3 with advice.
  const refused = await callTool(client, 'autopsy_find', {
    pattern: 'UserService',
    repo_root: REPO_API_ROOT,
    snapshot_id: 'ghost-snapshot-00000000',
  });
  assert.equal(refused.isError, false, 'a refusal is an evidence answer, not a transport error');
  assert.equal(refused.envelope.command_id, 'find');
  assert.equal(refused.envelope.verdict, 'ERROR');
  assert.equal(refused.envelope.coverage_state, 'error');
  assert.ok(refused.envelope.repair, 'the refusal carries the repair triple');
  assert.equal(typeof refused.envelope.repair.what_failed, 'string');
  assert.equal(typeof refused.envelope.repair.why, 'string');
  assert.equal(typeof refused.envelope.repair.next_action, 'string');
  assert.equal(typeof refused.envelope.payload.error, 'string', 'the engine refusal remains visible in payload');

  // A ghost snapshot pin on impact is also an enveloped exit-3 refusal with advice.
  const ghost = await callTool(client, 'autopsy_impact', {
    symbol: SEED_STABLE_ID,
    repo_root: REPO_API_ROOT,
    snapshot_id: 'ghost-snapshot-00000000',
    offline: true,
  });
  assert.equal(ghost.envelope.command_id, 'impact');
  assert.equal(ghost.envelope.verdict, 'ERROR');
  assert.ok(ghost.envelope.repair, 'ghost-pin refusal carries advice');
  assert.equal(ghost.envelope.error, undefined);
});

test('MCP impact reaches the current authenticated daemon process', async (t) => {
  const workspace = freshWorkspaceCopy('synevid-mcp-daemon-impact-');
  const client = await startMcpServer({ cwd: workspace, daemon: true });
  t.after(async () => {
    await client.close();
    fs.rmSync(workspace, { recursive: true, force: true });
  });

  const impact = await callTool(client, 'autopsy_impact', {
    symbol: SEED_STABLE_ID,
    repo_root: workspace,
    profile: 'callers',
  });
  assert.equal(impact.isError, false, impact.text);
  assert.equal(impact.envelope.command_id, 'impact');
  assert.ok(!['ERROR', 'UNAVAILABLE'].includes(impact.envelope.verdict), impact.text);
  assert.ok(impact.envelope.repository_id, 'the daemon supplies the active repository identity');
  assert.ok(impact.envelope.canonical_path, 'the daemon supplies the canonical repository path');
  assert.ok(impact.envelope.snapshot_id, 'the result is pinned to the daemon snapshot');
  assert.ok(impact.envelope.blake3_digest.startsWith('blake3:'), 'the daemon result has a real digest');
  assert.ok(impact.envelope.payload.impact, 'the daemon result contains impact evidence');
});

test('autopsy://tools resource serves the full deterministic toolspec', async (t) => {
  const client = await startMcpServer();
  t.after(() => client.close());

  const read = await client.request('resources/read', { uri: 'autopsy://tools' });
  const spec = JSON.parse(read.contents[0].text);
  assert.equal(spec.format_version, '0.0.1');
  assert.ok(spec.tools.length >= 22, 'every current subcommand is listed');
  assert.ok(spec.exit_codes, 'the exit-code contract travels with the spec');
  assert.ok(spec.feedback, 'the feedback channel travels with the spec');
});
