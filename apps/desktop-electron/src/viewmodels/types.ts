// Phase 8: Electron View Model Types
// Self-contained types for Electron renderer/main processes

// ============================================================================
// CORE TYPES (mirroring web workspace for consistency)
// ============================================================================

export type Verdict = 
  | 'PASS' 
  | 'FAIL' 
  | 'WARN' 
  | 'PARTIAL' 
  | 'UNKNOWN' 
  | 'ERROR' 
  | 'UNAVAILABLE';

export type CoverageState = 
  | 'verified' 
  | 'partial' 
  | 'unknown' 
  | 'unavailable' 
  | 'error';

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

// ============================================================================
// EVIDENCE PRESENTATION VIEW MODELS
// ============================================================================

export interface EvidenceViewModel {
  scope: AnalysisScope;
  gaps: AnalysisGap[];
  provenance: ProvenanceViewModel;
  affected: AffectedElementsViewModel;
  baseline: BaselineIdentity;
  session: SessionIdentity | null;
  receipt: EvidenceReceiptViewModel;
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
  callPath: string[];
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
  action?: () => Promise<void>;
  metadata?: Record<string, unknown>;
}

export interface AnalysisError {
  code: string;
  message: string;
  details: Record<string, unknown>;
  operation: string;
  timestamp: number;
  isRetryable: boolean;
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
  x?: number;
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
  evidence: string;
}

export interface FindingLocationViewModel {
  filePath: string;
  line: number;
  column: number;
  length: number;
  context: string;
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
// ELECTRON-SPECIFIC EXTENSIONS
// ============================================================================

export interface ElectronRepositoryViewModel extends RepositoryViewModel {
  daemonManaged: boolean;
  daemonPid?: number;
  dataDir: string;
}

export interface ElectronAppState {
  daemon: ElectronDaemonState;
  ui: UIState;
  windows: ElectronWindowState[];
}

export interface ElectronDaemonState {
  status: 'stopped' | 'starting' | 'running' | 'stopping' | 'error';
  pid?: number;
  port: number;
  url: string;
  version?: string;
  uptime?: number;
  memoryUsage?: number;
  error?: string;
}

export interface ElectronWindowState {
  id: number;
  type: 'main' | 'splash' | 'settings' | 'evidence' | 'graph';
  visible: boolean;
  bounds?: { x: number; y: number; width: number; height: number };
}

export interface ElectronConfigViewModel {
  daemon: {
    port: number;
    host: string;
    dataDir: string;
    managedRuntime: boolean;
    noAuth: boolean;
    logLevel: string;
  };
  ui: {
    theme: 'light' | 'dark' | 'system';
    reducedMotion: boolean;
    highContrast: boolean;
  };
  repository: {
    autoDiscover: boolean;
    defaultPath?: string;
  };
}

// ============================================================================
// UTILITY FUNCTIONS
// ============================================================================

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

export function isLoadingState(state: UIState): boolean {
  return ['CONNECTING', 'SCANNING', 'RECONNECTING'].includes(state.kind);
}

export function isErrorState(state: UIState): boolean {
  return ['FAILED_ANALYSIS', 'UNAVAILABLE_DAEMON', 'AUTH_FAILURE'].includes(state.kind);
}

export function isWarningState(state: UIState): boolean {
  return ['STALE', 'PARTIAL_COVERAGE', 'UNKNOWN_BEHAVIOR', 'TRUNCATION'].includes(state.kind);
}

export function isSuccessState(state: UIState): boolean {
  return state.kind === 'READY';
}

export function canRetry(state: UIState): boolean {
  return ['FAILED_ANALYSIS', 'UNAVAILABLE_DAEMON', 'AUTH_FAILURE', 'CANCELLATION'].includes(state.kind);
}

export function getRecoveryActions(state: UIState): RecoveryAction[] {
  switch (state.kind) {
    case 'FAILED_ANALYSIS':
      return [
        createRecoveryAction('RETRY', { operation: 'analysis' }),
        createRecoveryAction('REBASELINE', { operation: 'analysis' }),
        createRecoveryAction('RECONNECT', { operation: 'analysis' }),
      ];
    case 'UNAVAILABLE_DAEMON':
      return [createRecoveryAction('RECONNECT', { operation: 'daemon' })];
    case 'AUTH_FAILURE':
      return [createRecoveryAction('REAUTH', { operation: 'auth' })];
    case 'CANCELLATION':
      return state.kind === 'CANCELLATION' && (state as any).canRetry 
        ? [createRecoveryAction('RETRY', { operation: (state as any).operation })] 
        : [];
    case 'STALE':
      return [createRecoveryAction('RETRY', { operation: 'refresh' })];
    case 'PARTIAL_COVERAGE':
      return [createRecoveryAction('CHECK_CONFIG', { operation: 'coverage' })];
    default:
      return [];
  }
}