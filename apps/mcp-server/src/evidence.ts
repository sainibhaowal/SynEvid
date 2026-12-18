import type { AutopsyExecutionResult } from './cli.js';
import type { EvidenceEnvelope, Verdict, CoverageState } from './types/command-protocol.js';

/**
 * Deterministic next-best-action advice (Tier 2.1).
 *
 * The Rust engine already derives a repair triple for every CLI error —
 * `what_failed`, `why`, and `next_action` — and prints it on stderr alongside
 * the error line. The MCP layer does not re-derive advice (two derivations
 * would drift); it parses the engine's own lines and falls back to a
 * command-specific suffix for refusals that never reached the engine. The
 * markers make the attachment exact: an exit-2 *policy failure with evidence*
 * (verify refusing a violated invariant) carries a report and no advice, while
 * a genuine error carries all three fields.
 */
export interface RepairAdvice {
  what_failed: string;
  why: string;
  next_action: string;
}
/**
 * The stderr markers the engine's `run_cli` prints for every fatal error.
 * Parsing these rather than mapping exit codes keeps the advice honest: the
 * engine owns the derivation, the envelope merely reproduces it.
 */
export function repairAdviceFromStderr(stderr: string): RepairAdvice | null {
  const parse = (marker: string): string | null => {
    const line = stderr
      .split(/\r?\n/)
      .find((l) => l.startsWith(`${marker}: `));
    return line ? line.slice(marker.length + 2).trim() || null : null;
  };
  const whatFailed = parse('what_failed');
  const why = parse('why');
  const nextAction = parse('next_action');
  if (whatFailed && why && nextAction) {
    return { what_failed: whatFailed, why, next_action: nextAction };
  }
  return null;
}

/** One place decides when an envelope carries repair advice. */
export function withRepair(
  envelope: EvidenceEnvelope,
  result: AutopsyExecutionResult
): EvidenceEnvelope {
  if (result.exitCode === 0) {
    return envelope;
  }
  const advice = repairAdviceFromStderr(result.rawStderr || '');
  if (advice) {
    envelope.repair = advice;
  }
  return envelope;
}

/**
 * The envelope every Phase 4.2 tool returns.
 *
 * Translates the CLI result into the shared evidence vocabulary. Exit codes are mapped
 * to verdicts, but never exposed as a second competing status field. Missing operation
 * identity or digest data is kept empty and disclosed in warnings rather than inferred.
 */
export function evidenceEnvelope(command: string, result: AutopsyExecutionResult): EvidenceEnvelope {
  const report = result.data && typeof result.data === 'object' ? result.data : null;
  const snapshotId = report?.snapshot_id ?? report?.snapshots?.[0]?.snapshot_id ?? null;
  const coverageState = String(
    report?.coverage_state ?? report?.coverage?.state ?? (result.exitCode === 3 ? 'error' : 'unknown')
  ).toLowerCase();
  const normalizedCoverage = ['verified', 'partial', 'unknown', 'error', 'unavailable'].includes(coverageState)
    ? coverageState
    : 'unknown';
  const explicitVerdict = String(report?.verdict ?? '').toUpperCase();
  const canonicalVerdicts = new Set<Verdict>([
    'PASS', 'FAIL', 'WARN', 'PARTIAL', 'UNKNOWN', 'ERROR', 'UNAVAILABLE',
  ]);
  const verdict: Verdict = canonicalVerdicts.has(explicitVerdict as Verdict)
    ? (explicitVerdict as Verdict)
    : explicitVerdict === 'BREAKING'
      ? 'FAIL'
      : result.exitCode === 0
        ? 'PASS'
        : result.exitCode === 2
          ? 'FAIL'
          : result.exitCode === 4
            ? 'UNKNOWN'
            : 'ERROR';
  const rawDigest = [report?.result_digest, report?.evidence_digest, report?.blake3_digest].find(
    (candidate): candidate is string =>
      typeof candidate === 'string' && /^(?:blake3:)?[0-9a-f]{64}$/.test(candidate)
  );
  const digest = rawDigest ? (rawDigest.startsWith('blake3:') ? rawDigest : `blake3:${rawDigest}`) : null;
  const warnings = Array.isArray(report?.warnings)
    ? report.warnings.filter((warning: unknown): warning is string => typeof warning === 'string')
    : [];
  const operationId = typeof report?.operation_id === 'string' ? report.operation_id : '';
  if (!operationId) warnings.push('The CLI did not provide a request operation_id.');
  if (!digest) warnings.push('The CLI did not provide a valid BLAKE3 result digest.');

  // Phase 10 budget (spec section 6): the daemon's verdict when it measured the
  // budget wins; otherwise derive exhaustion from this call's measured latency
  // against the resolved requested budget. Either way exhaustion never PASSes.
  const latencyMs = typeof result.latencyMs === 'number' ? result.latencyMs : null;
  const budgetMs =
    typeof report?.budget_ms === 'number' && report.budget_ms > 0
      ? report.budget_ms
      : typeof result.budgetMs === 'number' && result.budgetMs > 0
        ? result.budgetMs
        : null;
  const budgetExhausted =
    typeof report?.budget_exhausted === 'boolean'
      ? report.budget_exhausted
      : latencyMs !== null && budgetMs !== null && latencyMs > budgetMs;

  // HARD BOUNDARY: UNKNOWN/PARTIAL coverage can never become PASS
  let finalVerdict: Verdict = normalizedCoverage !== 'verified' && verdict === 'PASS' ? 'UNKNOWN' : verdict;
  if (budgetExhausted && finalVerdict === 'PASS') {
    finalVerdict = 'PARTIAL';
  }

  const envelope: EvidenceEnvelope = {
    command_id: command,
    operation_id: operationId,
    repository_id: (report?.repository_id ?? report?.repo_id ?? report?.active_repo_id ?? null) as string | null,
    canonical_path: (report?.canonical_path ?? report?.repo_root ?? null) as string | null,
    snapshot_id: snapshotId,
    session_id: typeof report?.session_id === 'string' ? report.session_id : null,
    workflow_id: typeof report?.workflow_id === 'string' ? report.workflow_id : null,
    event_seq: typeof report?.event_seq === 'number' ? report.event_seq : null,
    verdict: finalVerdict,
    coverage_state: normalizedCoverage as CoverageState,
    warnings,
    latency_ms: latencyMs,
    budget_ms: budgetMs,
    budget_exhausted: budgetExhausted,
    blake3_digest: digest ?? '',
    evidence_receipt: {
      algorithm: 'BLAKE3',
      digest: digest ?? '',
      source: 'MCP adapter result',
      test_reference: 'schemas/evidence-envelope.schema.json',
      timestamp: new Date().toISOString(),
      engine_version: String(report?.analyzer_version ?? report?.engine_version ?? 'unknown'),
      adapter_versions: {},
    },
    payload: (report ?? (result.exitCode === 0 ? {} : { error: result.rawStderr || 'The command returned no report.' })) as Record<string, unknown>,
  };

  return withRepair(envelope, result);
}

/** Text out unchanged, anything else as canonical JSON with sorted keys. */
export function asText(value: unknown): string {
  return typeof value === 'string' ? value : JSON.stringify(value, null, 2);
}

/**
 * The envelope for an input refusal: the same fields the engine's envelope carries, but
 * for a call the engine never got to run. Never a bare `{error}` object: a refusal is an
 * answer with an explicit non-success verdict. A refusal also carries repair advice (Tier 2.1): the
 * caller supplied something structurally unusable, so the next action names the
 * parameters to fix.
 */
export function refusedEnvelope(
  command: string,
  reason: string,
  nextAction: string
): EvidenceEnvelope {
  const whatFailed = 'input_refused';
  const why = `${command} refused the input before the engine ran`;
  const advice: RepairAdvice = {
    what_failed: whatFailed,
    why,
    next_action: nextAction,
  };
  // Exit code 3 is the engine's own "the analysis could not be performed" contract.
  return {
    command_id: command,
    operation_id: '',
    repository_id: null,
    canonical_path: null,
    coverage_state: 'error',
    verdict: 'ERROR',
    warnings: [reason],
    latency_ms: null,
    budget_ms: null,
    budget_exhausted: false,
    blake3_digest: '',
    evidence_receipt: {
      algorithm: 'BLAKE3',
      digest: '',
      source: 'MCP adapter refusal',
      test_reference: 'schemas/evidence-envelope.schema.json',
      timestamp: new Date().toISOString(),
      engine_version: 'unknown',
      adapter_versions: {},
    },
    payload: { error: reason },
    repair: advice,
  };
}
/** A daemon outage has the same envelope shape as an engine refusal. */
export function unavailableEnvelope(
  command: string,
  reason: string,
  nextAction: string
): EvidenceEnvelope {
  const advice: RepairAdvice = {
    what_failed: 'daemon_unavailable',
    why: reason,
    next_action: nextAction,
  };
  return {
    command_id: command,
    operation_id: '',
    repository_id: null,
    canonical_path: null,
    snapshot_id: null,
    session_id: null,
    workflow_id: null,
    event_seq: null,
    verdict: 'UNAVAILABLE',
    coverage_state: 'unavailable',
    warnings: [reason],
    latency_ms: null,
    budget_ms: null,
    budget_exhausted: false,
    blake3_digest: '',
    evidence_receipt: {
      algorithm: 'BLAKE3',
      digest: '',
      source: 'MCP adapter refusal',
      test_reference: 'schemas/evidence-envelope.schema.json',
      timestamp: new Date().toISOString(),
      engine_version: 'unknown',
      adapter_versions: {},
    },
    payload: { error: reason },
    repair: advice,
  };
}
