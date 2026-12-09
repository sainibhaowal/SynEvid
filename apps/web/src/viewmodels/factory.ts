// Phase 8: View Model Factory
// Transforms EvidenceEnvelope + API responses → typed View Models
// Pure functions, no side effects, fully testable

import type {
  EvidenceEnvelope,
  Verdict,
  CoverageState,
  EvidenceReceipt,
} from '../types/evidence-envelope';
import type {
  UIState,
  RepositoryViewModel,
  EvidenceViewModel,
  ImpactViewModel,
  VerifyViewModel,
  TimelineViewModel,
  CoverageSummary,
  AnalysisScope,
  AnalysisGap,
  ProvenanceViewModel,
  AffectedElementsViewModel,
  DamagedCallerViewModel,
  DeadSymbolViewModel,
  BrokenImportViewModel,
  SyntaxErrorViewModel,
  BaselineIdentity,
  SessionIdentity,
  EvidenceReceiptViewModel,
  RecoveryAction,
  BlastRadiusViewModel,
  CallGraphViewModel,
  CallGraphNodeViewModel,
  CallGraphEdgeViewModel,
  VerifyFindingViewModel,
  FindingLocationViewModel,
  GateViewModel,
  VerifySummaryViewModel,
} from './types';
import { createRecoveryAction } from './types';

// Re-export for convenience
export { createRecoveryAction };

// ============================================================================
// MAIN FACTORY FUNCTIONS
// ============================================================================

/**
 * Create base EvidenceViewModel from any EvidenceEnvelope
 */
export function createEvidenceViewModel(
  envelope: EvidenceEnvelope,
  operation: AnalysisScope['operation'],
  requestContext: Partial<AnalysisScope> = {}
): EvidenceViewModel {
  const coverage = computeCoverageSummaryFromEnvelope(envelope);
  const gaps = extractGaps(envelope);
  const provenance = extractProvenance(envelope);
  const affected = extractAffectedElements(envelope);
  const baseline = extractBaselineIdentity(envelope);
  const session = extractSessionIdentity(envelope);
  const receipt = extractReceipt(envelope);
  const recovery = deriveRecoveryAction(envelope, operation);

  return {
    scope: {
      operation,
      seedSymbols: requestContext.seedSymbols ?? [],
      maxDepth: requestContext.maxDepth ?? null,
      budget: requestContext.budget ?? null,
      edgeKinds: requestContext.edgeKinds ?? [],
      timestamp: Date.now(),
    },
    gaps,
    provenance,
    affected,
    baseline,
    session,
    receipt,
    recovery,
  };
}

/**
 * Create Impact-specific View Model
 */
export function createImpactViewModel(
  envelope: EvidenceEnvelope,
  requestContext: { seedSymbols: string[]; maxDepth?: number; budget?: number; edgeKinds?: string[] }
): ImpactViewModel {
  const base = createEvidenceViewModel(envelope, 'IMPACT', requestContext);
  const blastRadius = computeBlastRadius(envelope);
  const callGraph = computeCallGraph(envelope);
  const recommendations = generateRecommendations(envelope);

  return {
    ...base,
    verdict: envelope.verdict ?? 'UNKNOWN',
    coverage: envelope.coverage_state ?? 'unknown',
    blastRadius,
    callGraph,
    recommendations,
  };
}

/**
 * Create Verify-specific View Model
 */
export function createVerifyViewModel(
  envelope: EvidenceEnvelope
): VerifyViewModel {
  const base = createEvidenceViewModel(envelope, 'VERIFY');
  const findings = extractVerifyFindings(envelope);
  const gates = extractGates(envelope);
  const summary = computeVerifySummary(findings);

  return {
    ...base,
    verdict: envelope.verdict ?? 'UNKNOWN',
    coverage: envelope.coverage_state ?? 'unknown',
    findings,
    gates,
    summary,
  };
}

/**
 * Create Session/Timeline View Model
 */
export function createTimelineViewModel(
  envelope: EvidenceEnvelope,
  sessionData: any // From /api/v1/sessions/:id
): TimelineViewModel {
  const events = extractTimelineEvents(envelope, sessionData);

  return {
    session: sessionData,
    events,
    cursor: sessionData?.totalEventsCount ?? 0,
    canReplay: sessionData?.status === 'ACTIVE' || sessionData?.status === 'CLOSED',
  };
}

/**
 * Create Repository View Model from status API
 */
export function createRepositoryViewModel(status: any): RepositoryViewModel {
  return {
    id: status.repo_id,
    name: status.display_name,
    rootPath: status.root_path,
    activeBranch: status.active_branch,
    headCommit: {
      oid: status.head_commit_oid,
      shortOid: status.head_commit_oid?.slice(0, 8) ?? '',
      message: '',
      author: '',
      timestamp: 0,
      parents: [],
    },
    languages: status.languages?.map((l: any) => ({
      language: l.name,
      files: l.files,
      lines: l.lines,
      percentage: l.percentage,
    })) ?? [],
    lastBaseline: status.latest_snapshot ? {
      id: status.latest_snapshot.snap_id,
      commitOid: status.latest_snapshot.commit_oid,
      timestamp: status.latest_snapshot.timestamp,
      filesScanned: status.latest_snapshot.files_count,
      symbolsFound: status.latest_snapshot.symbols_count,
      edgesFound: status.latest_snapshot.edges_count,
      coverage: { verified: 0, partial: 0, unknown: 0, unavailable: 0, error: 0, total: 0, percentageVerified: 0 },
      blake3Digest: status.latest_snapshot.blake3_digest,
      durationMs: 0,
    } : null,
    session: null,
    stats: {
      totalFiles: status.total_files ?? 0,
      totalSymbols: status.total_symbols ?? 0,
      totalEdges: status.total_edges ?? 0,
      lastAnalysisDurationMs: 0,
      storageSizeBytes: 0,
    },
  };
}

// ============================================================================
// EXTRACTION HELPERS
// ============================================================================

function computeCoverageSummaryFromEnvelope(envelope: EvidenceEnvelope): CoverageSummary {
  // EvidenceEnvelope has coverage_state, not findings array
  // We'll derive from coverage_state and warnings
  const coverage = envelope.coverage_state ?? 'unknown';
  const counts = { verified: 0, partial: 0, unknown: 0, unavailable: 0, error: 0 };
  
  switch (coverage) {
    case 'verified': counts.verified = 1; break;
    case 'partial': counts.partial = 1; break;
    case 'unknown': counts.unknown = 1; break;
    case 'unavailable': counts.unavailable = 1; break;
    case 'error': counts.error = 1; break;
  }
  const total = 1;
  return {
    ...counts,
    total,
    percentageVerified: coverage === 'verified' ? 100 : 0,
  };
}

function extractGaps(envelope: EvidenceEnvelope): AnalysisGap[] {
  const gaps: AnalysisGap[] = [];

  // Check coverage state for unknown/partial
  if (envelope.coverage_state === 'unknown' || envelope.coverage_state === 'partial') {
    gaps.push({
      kind: 'DYNAMIC_IMPORT',
      description: 'Dynamic imports or reflection prevent complete analysis',
      affectedSymbols: [],
      files: [],
      severity: envelope.coverage_state === 'unknown' ? 'HIGH' : 'MEDIUM',
    });
  }

  // Check for unsupported languages from warnings
  const unsupportedLangs = envelope.warnings?.filter(w => w.includes('unsupported')) ?? [];
  if (unsupportedLangs.length) {
    gaps.push({
      kind: 'UNSUPPORTED_LANGUAGE',
      description: `Languages not supported: ${unsupportedLangs.join(', ')}`,
      affectedSymbols: [],
      files: [],
      severity: 'MEDIUM',
    });
  }

  return gaps;
}

function extractProvenance(envelope: EvidenceEnvelope): ProvenanceViewModel {
  return {
    source: 'DAEMON',
    daemonVersion: '0.6.0',
    analysisDurationMs: envelope.latency_ms ?? 0,
    cacheHit: false,
    warnings: envelope.warnings ?? [],
  };
}

function extractAffectedElements(envelope: EvidenceEnvelope): AffectedElementsViewModel {
  // EvidenceEnvelope has flattened payload - extract from known keys
  const damagedCallers: DamagedCallerViewModel[] = [];
  const newlyDeadSymbols: DeadSymbolViewModel[] = [];
  const brokenImports: BrokenImportViewModel[] = [];
  const syntaxErrors: SyntaxErrorViewModel[] = [];

  // Extract from flattened payload keys
  const payload = envelope as any;
  
  if (payload.damaged_callers && Array.isArray(payload.damaged_callers)) {
    for (const f of payload.damaged_callers) {
      damagedCallers.push({
        stableId: f.stable_id ?? f.entity_id ?? '',
        qualifiedName: f.qualified_name ?? f.entity_id ?? '',
        filePath: f.file_path ?? '',
        line: f.line ?? f.calling_line ?? 0,
        column: f.column ?? f.calling_col ?? 0,
        diagnostic: f.diagnostic ?? f.message ?? '',
        severity: mapSeverity(f.severity),
        callPath: f.call_path ?? [],
      });
    }
  }

  if (payload.newly_dead_symbols && Array.isArray(payload.newly_dead_symbols)) {
    for (const f of payload.newly_dead_symbols) {
      newlyDeadSymbols.push({
        stableId: f.stable_id ?? f.entity_id ?? '',
        qualifiedName: f.qualified_name ?? f.entity_id ?? '',
        filePath: f.file_path ?? '',
        kind: mapSymbolKind(f.symbol_kind),
        reason: f.message ?? '',
      });
    }
  }

  if (payload.broken_imports && Array.isArray(payload.broken_imports)) {
    for (const f of payload.broken_imports) {
      brokenImports.push({
        filePath: f.file_path ?? '',
        line: f.line ?? 0,
        importPath: f.import_path ?? '',
        reason: f.message ?? '',
      });
    }
  }

  if (payload.syntax_errors && Array.isArray(payload.syntax_errors)) {
    for (const f of payload.syntax_errors) {
      syntaxErrors.push({
        filePath: f.file_path ?? '',
        line: f.line ?? 0,
        column: f.column ?? 0,
        message: f.message ?? '',
      });
    }
  }

  return {
    damagedCallers,
    newlyDeadSymbols,
    brokenImports,
    syntaxErrors,
    totalAffected: damagedCallers.length + newlyDeadSymbols.length + brokenImports.length + syntaxErrors.length,
  };
}

function extractBaselineIdentity(envelope: EvidenceEnvelope): BaselineIdentity {
  return {
    snapshotId: (envelope as any).snapshot_id ?? '',
    commitOid: (envelope as any).commit_oid ?? '',
    commitShort: ((envelope as any).commit_oid ?? '').slice(0, 8),
    branch: (envelope as any).branch ?? '',
    timestamp: (envelope as any).timestamp ?? Date.now(),
    blake3Digest: envelope.blake3_digest ?? '',
  };
}

function extractSessionIdentity(envelope: EvidenceEnvelope): SessionIdentity | null {
  if (!envelope.session_id) return null;
  return {
    sessionId: envelope.session_id,
    workflowId: envelope.workflow_id ?? null,
    eventSeq: envelope.event_seq ?? 0,
    actor: (envelope as any).actor ?? '',
  };
}

function extractReceipt(envelope: EvidenceEnvelope): EvidenceReceiptViewModel {
  return {
    digest: envelope.blake3_digest ?? '',
    operationId: envelope.operation_id ?? '',
    timestamp: Date.now(),
    verified: envelope.blake3_digest != null,
  };
}

function deriveRecoveryAction(envelope: EvidenceEnvelope, operation: string): RecoveryAction {
  // If verification failed, suggest re-baseline
  if (envelope.verdict === 'FAIL' && operation === 'VERIFY') {
    return createRecoveryAction('REBASELINE', { operation });
  }

  // If coverage is unknown/partial, suggest adding types
  if (envelope.coverage_state === 'unknown' || envelope.coverage_state === 'partial') {
    return createRecoveryAction('CHECK_CONFIG', { operation, reason: 'Add type annotations to improve coverage' });
  }

  // If daemon error, suggest reconnect
  if (envelope.verdict === 'ERROR' || envelope.verdict === 'UNAVAILABLE') {
    return createRecoveryAction('RECONNECT', { operation });
  }

  // Default: retry
  return createRecoveryAction('RETRY', { operation });
}

function computeBlastRadius(envelope: EvidenceEnvelope): BlastRadiusViewModel {
  const payload = envelope as any;
  const damaged = payload.damaged_callers ?? [];
  const dead = payload.newly_dead_symbols ?? [];
  const affected = [...damaged, ...dead];
  const totalSymbols = payload.total_symbols ?? 0;
  const affectedCount = affected.length;
  const verified = totalSymbols - affectedCount;
  const percentageVerified = totalSymbols > 0 ? Math.round((verified / totalSymbols) * 100) : 100;

  return {
    totalSymbols,
    affectedSymbols: affectedCount,
    affectedFiles: new Set(affected.map((f: any) => f.file_path).filter(Boolean)).size,
    maxDepth: payload.max_depth ?? 0,
    byLayer: payload.by_layer ?? {},
    byLanguage: payload.by_language ?? {},
    // Coverage breakdown (mirrors CoverageSummary for UI convenience)
    verified,
    partial: 0,
    unknown: 0,
    unavailable: 0,
    error: affectedCount,
    percentageVerified,
    // Target node info
    targetNode: payload.target_node ? {
      stableId: payload.target_node.stable_id,
      qualifiedName: payload.target_node.qualified_name,
      filePath: payload.target_node.file_path,
      line: payload.target_node.line,
      column: payload.target_node.column,
    } : null,
    // Raw callers/callees for detailed UI
    damagedCallers: (payload.damaged_callers ?? []).map((c: any) => ({
      stableId: c.stable_id,
      qualifiedName: c.qualified_name,
      filePath: c.file_path,
      line: c.line,
      column: c.column,
      diagnostic: c.diagnostic,
      severity: c.severity,
      callPath: c.call_path ?? [],
    })),
    callees: (payload.outgoing_callees ?? []).map((c: any) => ({
      stableId: c.stable_id,
      qualifiedName: c.qualified_name,
      filePath: c.file_path,
      line: c.line,
      column: c.column,
    })),
  };
}

function computeCallGraph(envelope: EvidenceEnvelope): CallGraphViewModel {
  const payload = envelope as any;
  const graph = payload.call_graph ?? { nodes: [], edges: [], clusters: [] };

  return {
    nodes: graph.nodes.map((n: any) => ({
      id: n.id,
      stableId: n.stable_id,
      qualifiedName: n.qualified_name,
      filePath: n.file_path,
      kind: n.kind,
      status: n.status,
      severity: n.severity,
      x: n.x,
      y: n.y,
      z: n.z,
    })),
    edges: graph.edges.map((e: any) => ({
      source: e.source,
      target: e.target,
      kind: e.kind,
      confidence: e.confidence,
    })),
    clusters: graph.clusters.map((c: any) => ({
      id: c.id,
      label: c.label,
      nodes: c.nodes,
      color: c.color,
    })),
  };
}

function generateRecommendations(envelope: EvidenceEnvelope): any[] {
  const payload = envelope as any;
  const damaged = payload.damaged_callers ?? [];
  const dead = payload.newly_dead_symbols ?? [];
  const recommendations: any[] = [];

  if (damaged.length > 0) {
    recommendations.push({
      type: 'ADD_TEST',
      priority: 'HIGH',
      targetSymbol: damaged[0].qualified_name ?? damaged[0].entity_id ?? '',
      description: `Add tests for ${damaged.length} damaged caller(s) to catch regressions`,
      estimatedEffort: 'MEDIUM',
    });
  }

  if (dead.length > 0) {
    recommendations.push({
      type: 'DOCUMENT',
      priority: 'LOW',
      targetSymbol: dead[0].qualified_name ?? dead[0].entity_id ?? '',
      description: `Document or remove ${dead.length} dead symbol(s)`,
      estimatedEffort: 'LOW',
    });
  }

  return recommendations;
}

function extractVerifyFindings(envelope: EvidenceEnvelope): VerifyFindingViewModel[] {
  const payload = envelope as any;
  const findings = payload.findings ?? [];

  return findings.map((f: any) => ({
    ruleId: f.rule_id ?? '',
    ruleName: f.rule_name ?? f.rule_id ?? '',
    status: f.status ?? 'UNKNOWN',
    severity: mapSeverity(f.severity),
    message: f.message,
    entities: f.entities ?? [],
    locations: (f.locations ?? []).map((l: any) => ({
      filePath: l.file_path,
      line: l.line,
      column: l.column,
      length: l.length,
      context: l.context,
    })),
    coverage: f.coverage ?? 'unknown',
    evidence: f.evidence ?? f.message,
  }));
}

function extractGates(envelope: EvidenceEnvelope): GateViewModel[] {
  const payload = envelope as any;
  return (payload.gates ?? []).map((g: any) => ({
    id: g.id,
    name: g.name,
    status: g.status,
    severity: g.severity,
    failingRules: g.failing_rules ?? [],
    description: g.description,
  }));
}

function computeVerifySummary(findings: VerifyFindingViewModel[]): VerifySummaryViewModel {
  const bySeverity: Record<string, number> = {};
  for (const f of findings) {
    bySeverity[f.severity] = (bySeverity[f.severity] ?? 0) + 1;
  }
  const passed = findings.filter(f => f.status === 'PASS').length;
  const total = findings.length;
  return {
    totalRules: findings.length,
    passed,
    failed: findings.filter(f => f.status === 'FAIL').length,
    warned: findings.filter(f => f.status === 'WARN').length,
    partial: findings.filter(f => f.status === 'PARTIAL').length,
    unknown: findings.filter(f => f.status === 'UNKNOWN').length,
    bySeverity,
    percentageVerified: total > 0 ? Math.round((passed / total) * 100) : 100,
  };
}

function extractTimelineEvents(envelope: EvidenceEnvelope, sessionData: any): any[] {
  return (sessionData.events ?? []).map((e: any) => ({
    seq: e.seq_id,
    timestamp: e.timestamp,
    type: e.event_type,
    actor: e.actor_name,
    target: e.target_symbol ?? e.target_file ?? '',
    verdict: e.verdict,
    summary: e.summary,
    evidence: e.evidence_json ? createEvidenceViewModel(e.evidence_json, e.event_type) : null,
    tokensSpent: e.tokens_spent,
    tokensSaved: e.tokens_saved,
  }));
}

// ============================================================================
// MAPPING HELPERS
// ============================================================================

function mapSeverity(sev?: string): 'HIGH' | 'MEDIUM' | 'LOW' {
  switch (sev?.toUpperCase()) {
    case 'HIGH':
    case 'ERROR':
    case 'CRITICAL':
      return 'HIGH';
    case 'MEDIUM':
    case 'WARN':
    case 'WARNING':
      return 'MEDIUM';
    default:
      return 'LOW';
  }
}

function mapSymbolKind(kind?: string): DeadSymbolViewModel['kind'] {
  switch (kind?.toUpperCase()) {
    case 'FUNCTION':
    case 'METHOD':
    case 'CLASS':
    case 'VARIABLE':
    case 'TYPE':
      return kind.toUpperCase() as DeadSymbolViewModel['kind'];
    default:
      return 'FUNCTION';
  }
}

// ============================================================================
// COVERAGE COMPUTATION FOR VIEW MODELS
// ============================================================================

/**
 * Compute CoverageSummary from EvidenceViewModel
 * Used by UIStateMachine for PARTIAL_COVERAGE state
 */
export function computeCoverageSummary(evidence: EvidenceViewModel): CoverageSummary {
  const affected = evidence.affected;
  const gaps = evidence.gaps;
  
  // Count based on affected elements and gaps
  let verified = 0;
  let partial = 0;
  let unknown = 0;
  let unavailable = 0;
  let error = 0;

  // Each damaged caller with HIGH severity = error, MEDIUM = partial, LOW = verified (assumed fixed)
  for (const caller of affected.damagedCallers) {
    switch (caller.severity) {
      case 'HIGH': error++; break;
      case 'MEDIUM': partial++; break;
      case 'LOW': verified++; break;
    }
  }

  // Dead symbols = error
  error += affected.newlyDeadSymbols.length;

  // Broken imports = error
  error += affected.brokenImports.length;

  // Syntax errors = error
  error += affected.syntaxErrors.length;

  // Gaps contribute to unknown/partial
  for (const gap of gaps) {
    switch (gap.severity) {
      case 'HIGH': unknown++; break;
      case 'MEDIUM': partial++; break;
      case 'LOW': verified++; break;
    }
  }

  const total = verified + partial + unknown + unavailable + error;
  return {
    verified,
    partial,
    unknown,
    unavailable,
    error,
    total,
    percentageVerified: total > 0 ? Math.round((verified / total) * 100) : 100,
  };
}