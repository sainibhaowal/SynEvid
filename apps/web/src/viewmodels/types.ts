// Phase 8: Core View Model Types
// Shared types for transforming EvidenceEnvelope → UI state
// Used by Web, Electron, and VS Code Extension

import type { Verdict, CoverageState, EvidenceEnvelope, EvidenceReceipt } from '../types/evidence-envelope';

// ============================================================================
// UI STATE MACHINE - 14 Required States
// ============================================================================

export type UIState =
  | { kind: 'NO_REPOSITORY' }
  | { kind: 'CONNECTING'; attempt: number; maxAttempts: number }
  | { kind: 'SCANNING'; progress: number; stage: string }
  | { kind: 'READY'; repo: RepositoryViewModel; lastSync: number }
  | { kind: 'STALE'; repo: RepositoryViewModel; lastSync: number; ageMs: number }
  | { kind: 'RECONNECTING'; attempt: number; maxAttempts: number; lastError: string }
  | { kind: 'PARTIAL_COVERAGE'; repo: RepositoryViewModel; coverage: CoverageSummary; missing: string[] }
  | { kind: 'UNKNOWN_BEHAVIOR'; repo: RepositoryViewModel; reason: string; affectedSymbols: string[] }
  | { kind: 'FAILED_ANALYSIS'; repo: RepositoryViewModel; error: AnalysisError; recovery: RecoveryAction }
  | { kind: 'UNAVAILABLE_DAEMON'; lastKnownState: UIState | null; retryInMs: number }
  | { kind: 'EMPTY_RESULT'; repo: RepositoryViewModel; operation: string; reason: string }
  | { kind: 'AUTH_FAILURE'; error: AuthError; recovery: RecoveryAction }
  | { kind: 'CANCELLATION'; operation: string; progress: number; canRetry: boolean }
  | { kind: 'TRUNCATION'; repo: RepositoryViewModel; operation: string; total: number; shown: number; nextCursor: string | null };

// ============================================================================
// UI EVENTS
// ============================================================================

export type UIEvent =
  | { type: 'REPOSITORY_SELECTED'; repo: RepositoryViewModel }
  | { type: 'DAEMON_CONNECTING'; attempt: number; maxAttempts: number }
  | { type: 'DAEMON_CONNECTED'; repo: RepositoryViewModel }
  | { type: 'SCAN_STARTED'; stage: string }
  | { type: 'SCAN_PROGRESS'; progress: number; stage: string }
  | { type: 'SCAN_COMPLETED'; repo: RepositoryViewModel }
  | { type: 'DATA_STALE'; repo: RepositoryViewModel; ageMs: number }
  | { type: 'DAEMON_DISCONNECTED'; error: string }
  | { type: 'RECONNECTING'; attempt: number; maxAttempts: number; lastError: string }
  | { type: 'ANALYSIS_COMPLETED'; evidence: EvidenceViewModel; coverage: 'verified' | 'partial' | 'unknown' }
  | { type: 'ANALYSIS_FAILED'; error: AnalysisError; recovery: RecoveryAction }
  | { type: 'DAEMON_UNAVAILABLE'; lastState: UIState | null; retryInMs: number }
  | { type: 'EMPTY_RESULT'; operation: string; reason: string }
  | { type: 'AUTH_FAILED'; error: any; recovery: RecoveryAction }
  | { type: 'OPERATION_CANCELLED'; operation: string; progress: number; canRetry: boolean }
  | { type: 'RESULT_TRUNCATED'; total: number; shown: number; nextCursor: string | null }
  | { type: 'RETRY_REQUESTED' }
  | { type: 'REBASELINE_REQUESTED' }
  | { type: 'RECONNECT_REQUESTED' }
  | { type: 'REAUTH_REQUESTED' }
  | { type: 'DISMISS_ERROR' };

// ============================================================================
// REPOSITORY VIEW MODEL
// ============================================================================

export interface RepositoryViewModel {
  id: string;
  name: string;
  rootPath: string;
  activeBranch: string;
  headCommit: CommitViewModel;
  languages: LanguageStats[];
  lastBaseline: BaselineViewModel | null;
  session: SessionViewModel | null;
  stats: RepositoryStats;
}

export interface CommitViewModel {
  oid: string;
  shortOid: string;
  message: string;
  author: string;
  timestamp: number;
  parents: string[];
}

export interface LanguageStats {
  language: string;
  files: number;
  lines: number;
  percentage: number;
}

export interface BaselineViewModel {
  id: string;
  commitOid: string;
  timestamp: number;
  filesScanned: number;
  symbolsFound: number;
  edgesFound: number;
  coverage: CoverageSummary;
  blake3Digest: string;
  durationMs: number;
}

export interface SessionViewModel {
  id: string;
  kind: 'HUMAN' | 'AI_AGENT' | 'CI' | 'OTHER';
  actorName: string;
  baselineId: string;
  status: 'ACTIVE' | 'CLOSED' | 'FAILED';
  startedAt: number;
  eventsCount: number;
  filesTouched: number;
  workflows: WorkflowViewModel[];
}

export interface WorkflowViewModel {
  id: string;
  name: string;
  type: 'IMPACT' | 'VERIFY' | 'REFACTOR' | 'DEBUG' | 'OTHER';
  status: 'RUNNING' | 'COMPLETED' | 'FAILED';
  startEventSeq: number;
  endEventSeq: number | null;
  startedAt: number;
  completedAt: number | null;
}

export interface RepositoryStats {
  totalFiles: number;
  totalSymbols: number;
  totalEdges: number;
  lastAnalysisDurationMs: number;
  storageSizeBytes: number;
}

// ============================================================================
// COVERAGE & VERDICT VIEW MODELS
// ============================================================================

export interface CoverageSummary {
  verified: number;
  partial: number;
  unknown: number;
  unavailable: number;
  error: number;
  total: number;
  percentageVerified: number;
}

// computeCoverageSummary is implemented in factory.ts where it has access to the full envelope structure

// ============================================================================
// EVIDENCE PRESENTATION VIEW MODELS
// ============================================================================

export interface EvidenceViewModel {
  // What was analyzed
  scope: AnalysisScope;
  // What was NOT analyzed
  gaps: AnalysisGap[];
  // Why the result has its state
  provenance: ProvenanceViewModel;
  // Affected files and symbols
  affected: AffectedElementsViewModel;
  // Snapshot/commit identity
  baseline: BaselineIdentity;
  // Event/session identity
  session: SessionIdentity | null;
  // Receipt and digest
  receipt: EvidenceReceiptViewModel;
  // Next action
  recovery: RecoveryAction | null;
}

export interface AnalysisScope {
  operation: 'BASELINE' | 'IMPACT' | 'VERIFY' | 'DIFF' | 'SESSION';
  seedSymbols: string[];
  maxDepth: number | null;
  budget: number | null;
  edgeKinds: string[];
  timestamp: number;
}

export interface AnalysisGap {
  kind: 'DYNAMIC_IMPORT' | 'REFLECTION' | 'NATIVE_CODE' | 'UNSUPPORTED_LANGUAGE' | 'CONFIG_EXCLUDED' | 'SYMBOL_NOT_FOUND';
  description: string;
  affectedSymbols: string[];
  files: string[];
  severity: 'HIGH' | 'MEDIUM' | 'LOW';
}

export interface ProvenanceViewModel {
  source: 'DAEMON' | 'CACHE' | 'OFFLINE' | 'STALE';
  daemonVersion: string;
  analysisDurationMs: number;
  cacheHit: boolean;
  warnings: string[];
}

export interface AffectedElementsViewModel {
  damagedCallers: DamagedCallerViewModel[];
  newlyDeadSymbols: DeadSymbolViewModel[];
  brokenImports: BrokenImportViewModel[];
  syntaxErrors: SyntaxErrorViewModel[];
  totalAffected: number;
}

export interface DamagedCallerViewModel {
  stableId: string;
  qualifiedName: string;
  filePath: string;
  line: number;
  column: number;
  diagnostic: string;
  severity: 'HIGH' | 'MEDIUM' | 'LOW';
  callPath: string[]; // Chain from seed to this caller
}

export interface DeadSymbolViewModel {
  stableId: string;
  qualifiedName: string;
  filePath: string;
  kind: 'FUNCTION' | 'CLASS' | 'METHOD' | 'VARIABLE' | 'TYPE';
  reason: string;
}

export interface BrokenImportViewModel {
  filePath: string;
  line: number;
  importPath: string;
  reason: string;
}

export interface SyntaxErrorViewModel {
  filePath: string;
  line: number;
  column: number;
  message: string;
}

export interface BaselineIdentity {
  snapshotId: string;
  commitOid: string;
  commitShort: string;
  branch: string;
  timestamp: number;
  blake3Digest: string;
}

export interface SessionIdentity {
  sessionId: string;
  workflowId: string | null;
  eventSeq: number;
  actor: string;
}

export interface EvidenceReceiptViewModel {
  digest: string;
  operationId: string;
  timestamp: number;
  verified: boolean;
}

// ============================================================================
// ERROR & RECOVERY VIEW MODELS
// ============================================================================

export interface AnalysisError {
  code: string;
  message: string;
  details: Record<string, unknown>;
  operation: string;
  timestamp: number;
  isRetryable: boolean;
}

export interface AuthError {
  code: 'INVALID_TOKEN' | 'TOKEN_EXPIRED' | 'TOKEN_MISSING' | 'DAEMON_REJECTED';
  message: string;
  daemonUrl: string;
}

export interface RecoveryAction {
  type: 'RETRY' | 'REBASELINE' | 'RECONNECT' | 'REAUTH' | 'CHECK_CONFIG' | 'REPORT_ISSUE' | 'WAIT' | 'MANUAL';
  label: string;
  description: string;
  primary: boolean;
  action?: () => Promise<void>; // For interactive clients
  metadata?: Record<string, unknown>;
}

export function createRecoveryAction(type: RecoveryAction['type'], context: Record<string, unknown> = {}): RecoveryAction {
  const actions: Record<RecoveryAction['type'], Omit<RecoveryAction, 'type' | 'metadata'>> = {
    RETRY: { label: 'Retry', description: 'Attempt the operation again', primary: true },
    REBASELINE: { label: 'Create New Baseline', description: 'Run a fresh baseline to update analysis', primary: true },
    RECONNECT: { label: 'Reconnect to Daemon', description: 'Re-establish connection to the daemon', primary: true },
    REAUTH: { label: 'Re-authenticate', description: 'Regenerate loopback token and retry', primary: true },
    CHECK_CONFIG: { label: 'Check Configuration', description: 'Verify autopsy.toml and invariants.yml', primary: false },
    REPORT_ISSUE: { label: 'Report Issue', description: 'File a bug report with diagnostic details', primary: false },
    WAIT: { label: 'Wait and Retry', description: 'The operation may complete shortly', primary: false },
    MANUAL: { label: 'Manual Intervention Required', description: 'Requires user action outside the tool', primary: false },
  };
  return { type, ...actions[type], metadata: context };
}

// ============================================================================
// IMPACT-SPECIFIC VIEW MODELS
// ============================================================================

export interface ImpactViewModel extends EvidenceViewModel {
  verdict: Verdict;
  coverage: CoverageState;
  blastRadius: BlastRadiusViewModel;
  callGraph: CallGraphViewModel;
  recommendations: RecommendationViewModel[];
}

export interface BlastRadiusViewModel {
  totalSymbols: number;
  affectedSymbols: number;
  affectedFiles: number;
  maxDepth: number;
  byLayer: Record<string, { total: number; affected: number }>;
  byLanguage: Record<string, { total: number; affected: number }>;
  // Coverage breakdown (mirrors CoverageSummary for UI convenience)
  verified: number;
  partial: number;
  unknown: number;
  unavailable: number;
  error: number;
  percentageVerified: number;
  // Target node info
  targetNode?: {
    stableId: string;
    qualifiedName: string;
    filePath: string;
    line: number;
    column: number;
  } | null;
  // Raw callers/callees for detailed UI
  damagedCallers: DamagedCallerViewModel[];
  callees: CalleeViewModel[];
}

export interface CallGraphViewModel {
  nodes: CallGraphNodeViewModel[];
  edges: CallGraphEdgeViewModel[];
  clusters: CallGraphClusterViewModel[];
}

export interface CallGraphNodeViewModel {
  id: string;
  stableId: string;
  qualifiedName: string;
  filePath: string;
  kind: string;
  status: 'SEED' | 'AFFECTED' | 'UNCHANGED' | 'UNKNOWN';
  severity: 'HIGH' | 'MEDIUM' | 'LOW' | 'NONE';
  x?: number; // Canvas position
  y?: number;
  z?: number;
}

export interface CallGraphEdgeViewModel {
  source: string;
  target: string;
  kind: string;
  confidence: 'HIGH' | 'MEDIUM' | 'LOW';
}

export interface CallGraphClusterViewModel {
  id: string;
  label: string;
  nodes: string[];
  color: string;
}

export interface CalleeViewModel {
  stableId: string;
  qualifiedName: string;
  filePath: string;
  line: number;
  column: number;
}

export interface RecommendationViewModel {
  type: 'ADD_TEST' | 'UPDATE_TYPE' | 'REFERENCE' | 'DOCUMENT' | 'IGNORE';
  priority: 'HIGH' | 'MEDIUM' | 'LOW';
  targetSymbol: string;
  description: string;
  estimatedEffort: 'LOW' | 'MEDIUM' | 'HIGH';
}

// ============================================================================
// VERIFY-SPECIFIC VIEW MODELS
// ============================================================================

export interface VerifyViewModel extends EvidenceViewModel {
  verdict: Verdict;
  coverage: CoverageState;
  findings: VerifyFindingViewModel[];
  gates: GateViewModel[];
  summary: VerifySummaryViewModel;
}

export interface VerifyFindingViewModel {
  ruleId: string;
  ruleName: string;
  status: 'PASS' | 'FAIL' | 'WARN' | 'PARTIAL' | 'UNKNOWN' | 'ERROR' | 'UNAVAILABLE';
  severity: 'ERROR' | 'WARN' | 'INFO';
  message: string;
  entities: string[];
  locations: FindingLocationViewModel[];
  coverage: CoverageState;
  evidence: string; // Human-readable evidence summary
}

export interface FindingLocationViewModel {
  filePath: string;
  line: number;
  column: number;
  length: number;
  context: string; // Code snippet
}

export interface GateViewModel {
  id: string;
  name: string;
  status: 'PASS' | 'FAIL' | 'WARN';
  severity: 'ERROR' | 'WARN';
  failingRules: string[];
  description: string;
}

export interface VerifySummaryViewModel {
  totalRules: number;
  passed: number;
  failed: number;
  warned: number;
  partial: number;
  unknown: number;
  bySeverity: Record<string, number>;
  percentageVerified: number;
}

// ============================================================================
// SESSION/TIMELINE VIEW MODELS
// ============================================================================

export interface TimelineViewModel {
  session: SessionViewModel;
  events: TimelineEventViewModel[];
  cursor: number;
  canReplay: boolean;
}

export interface TimelineEventViewModel {
  seq: number;
  timestamp: number;
  type: 'EDIT' | 'IMPACT' | 'VERIFY' | 'BASELINE' | 'COMMIT' | 'BRANCH' | 'MERGE' | 'CUSTOM';
  actor: string;
  target: string;
  verdict: Verdict | null;
  summary: string;
  evidence: EvidenceViewModel | null;
  tokensSpent: number;
  tokensSaved: number;
}

// ============================================================================
// UTILITY FUNCTIONS
// ============================================================================

export function isTerminalState(state: UIState): boolean {
  return ['FAILED_ANALYSIS', 'AUTH_FAILURE', 'UNAVAILABLE_DAEMON'].includes(state.kind);
}

export function isErrorState(state: UIState): boolean {
  return ['FAILED_ANALYSIS', 'UNAVAILABLE_DAEMON', 'AUTH_FAILURE'].includes(state.kind);
}

export function getStateDisplayName(state: UIState): string {
  const names: Record<UIState['kind'], string> = {
    NO_REPOSITORY: 'No Repository',
    CONNECTING: 'Connecting...',
    SCANNING: 'Scanning Repository...',
    READY: 'Ready',
    STALE: 'Data Stale',
    RECONNECTING: 'Reconnecting...',
    PARTIAL_COVERAGE: 'Partial Coverage',
    UNKNOWN_BEHAVIOR: 'Unknown Behavior',
    FAILED_ANALYSIS: 'Analysis Failed',
    UNAVAILABLE_DAEMON: 'Daemon Unavailable',
    EMPTY_RESULT: 'No Results',
    AUTH_FAILURE: 'Authentication Failed',
    CANCELLATION: 'Operation Cancelled',
    TRUNCATION: 'Results Truncated',
  };
  return names[state.kind];
}

export function getStateSeverity(state: UIState): 'success' | 'warning' | 'error' | 'info' | 'loading' {
  switch (state.kind) {
    case 'READY': return 'success';
    case 'STALE':
    case 'PARTIAL_COVERAGE':
    case 'UNKNOWN_BEHAVIOR':
    case 'TRUNCATION': return 'warning';
    case 'FAILED_ANALYSIS':
    case 'UNAVAILABLE_DAEMON':
    case 'AUTH_FAILURE': return 'error';
    case 'CONNECTING':
    case 'SCANNING':
    case 'RECONNECTING': return 'loading';
    case 'NO_REPOSITORY':
    case 'EMPTY_RESULT':
    case 'CANCELLATION': return 'info';
  }
}