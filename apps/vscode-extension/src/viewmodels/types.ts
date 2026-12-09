// Phase 8: VS Code Extension View Model Types
// Adapted from web for VS Code extension context

import * as vscode from 'vscode';

// Re-define core types locally to avoid cross-workspace dependency
export type Verdict = 
  | 'PASS' | 'FAIL' | 'WARN' | 'PARTIAL' | 'UNKNOWN' | 'ERROR' | 'UNAVAILABLE';

export type CoverageState = 
  | 'verified' | 'partial' | 'unknown' | 'unavailable' | 'error';

// ============================================================================
// UI STATE MACHINE - 14 Required States (VS Code specific)
// ============================================================================

export type VSCodeUIState =
  | { kind: 'NO_REPOSITORY' }
  | { kind: 'CONNECTING'; attempt: number; maxAttempts: number }
  | { kind: 'SCANNING'; progress: number; stage: string }
  | { kind: 'READY'; repo: VSCodeRepositoryViewModel; lastSync: number }
  | { kind: 'STALE'; repo: VSCodeRepositoryViewModel; lastSync: number; ageMs: number }
  | { kind: 'RECONNECTING'; attempt: number; maxAttempts: number; lastError: string }
  | { kind: 'PARTIAL_COVERAGE'; repo: VSCodeRepositoryViewModel; coverage: CoverageSummary; missing: string[] }
  | { kind: 'UNKNOWN_BEHAVIOR'; repo: VSCodeRepositoryViewModel; reason: string; affectedSymbols: string[] }
  | { kind: 'FAILED_ANALYSIS'; repo: VSCodeRepositoryViewModel; error: VSCodeAnalysisError; recovery: VSCodeRecoveryAction }
  | { kind: 'UNAVAILABLE_DAEMON'; lastKnownState: VSCodeUIState | null; retryInMs: number }
  | { kind: 'EMPTY_RESULT'; repo: VSCodeRepositoryViewModel; operation: string; reason: string }
  | { kind: 'AUTH_FAILURE'; error: VSCodeAuthError; recovery: VSCodeRecoveryAction }
  | { kind: 'CANCELLATION'; operation: string; progress: number; canRetry: boolean }
  | { kind: 'TRUNCATION'; repo: VSCodeRepositoryViewModel; operation: string; total: number; shown: number; nextCursor: string | null };

// ============================================================================
// VS CODE SPECIFIC VIEW MODELS
// ============================================================================

export interface VSCodeRepositoryViewModel {
  id: string;
  name: string;
  workspaceFolder: string; // VS Code workspace folder path
  activeBranch: string;
  headCommit: string;
  languages: LanguageStats[];
  lastBaseline: VSCodeBaselineViewModel | null;
  stats: RepositoryStats;
}

export interface LanguageStats {
  language: string;
  files: number;
  lines: number;
  percentage: number;
}

export interface VSCodeBaselineViewModel {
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

export interface RepositoryStats {
  totalFiles: number;
  totalSymbols: number;
  totalEdges: number;
  lastAnalysisDurationMs: number;
}

export interface CoverageSummary {
  verified: number;
  partial: number;
  unknown: number;
  unavailable: number;
  error: number;
  total: number;
  percentageVerified: number;
}

export interface VSCodeAnalysisError {
  code: string;
  message: string;
  details: Record<string, unknown>;
  operation: string;
  timestamp: number;
  isRetryable: boolean;
}

export interface VSCodeAuthError {
  code: 'INVALID_TOKEN' | 'TOKEN_EXPIRED' | 'TOKEN_MISSING' | 'DAEMON_REJECTED';
  message: string;
  daemonUrl: string;
}

// Impact-specific view models (for diagnostics)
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

// Verify-specific view models (for diagnostics)
export interface VerifyFindingViewModel {
  ruleId: string;
  ruleName: string;
  status: 'PASS' | 'FAIL' | 'WARN' | 'PARTIAL' | 'UNKNOWN' | 'ERROR' | 'UNAVAILABLE';
  severity: 'ERROR' | 'WARN' | 'INFO';
  message: string;
  entities: string[];
  locations: FindingLocationViewModel[];
  coverage: 'verified' | 'partial' | 'unknown' | 'unavailable' | 'error';
  evidence: string;
}

export interface FindingLocationViewModel {
  filePath: string;
  line: number;
  column: number;
  length: number;
  context: string;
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

export interface VSCodeRecoveryAction {
  type: 'RETRY' | 'REBASELINE' | 'RECONNECT' | 'REAUTH' | 'CHECK_CONFIG' | 'REPORT_ISSUE' | 'WAIT' | 'MANUAL';
  label: string;
  description: string;
  primary: boolean;
  command?: string; // VS Code command to execute
  arguments?: unknown[];
}

// ============================================================================
// HOVER VIEW MODEL (for editor integration)
// ============================================================================

export interface HoverViewModel {
  symbol: string;
  filePath: string;
  line: number;
  verdict: Verdict;
  coverage: CoverageState;
  impactSummary: string;
  verifySummary: string;
  damagedCallersCount: number;
  failedRulesCount: number;
  recoveryActions: VSCodeRecoveryAction[];
  evidenceUri: string; // URI to open full evidence panel
}

// ============================================================================
// TREE VIEW MODELS (for sidebar)
// ============================================================================

export interface ImpactTreeItem {
  label: string;
  description?: string;
  tooltip?: string;
  iconPath?: string | { light: string; dark: string } | { light: string; dark: string; id: string } | any; // Allow vscode.ThemeIcon
  contextValue?: string;
  command?: { command: string; title: string; arguments: unknown[] };
  children?: ImpactTreeItem[];
  severity?: 'high' | 'medium' | 'low';
  data?: {
    symbolId: string;
    filePath: string;
    line: number;
  };
}

export interface VerifyTreeItem {
  label: string;
  description?: string;
  tooltip?: string;
  iconPath?: string | any; // Allow vscode.ThemeIcon
  contextValue?: string;
  command?: { command: string; title: string; arguments: unknown[] };
  children?: VerifyTreeItem[];
  status?: 'pass' | 'fail' | 'warn' | 'partial' | 'unknown' | 'error' | 'unavailable';
  data?: {
    ruleId: string;
    filePath: string;
    line: number;
  };
}

export interface SessionTreeItem {
  label: string;
  description?: string;
  tooltip?: string;
  iconPath?: string | any; // Allow vscode.ThemeIcon
  contextValue?: string;
  command?: { command: string; title: string; arguments: unknown[] };
  children?: SessionTreeItem[];
  data?: {
    sessionId: string;
    eventSeq: number;
  };
}

// ============================================================================
// DIAGNOSTIC VIEW MODEL (for Problems panel)
// ============================================================================

export interface DiagnosticViewModel {
  range: { startLine: number; startChar: number; endLine: number; endChar: number };
  message: string;
  severity: 'error' | 'warning' | 'info' | 'hint';
  source: 'synvid-impact' | 'synvid-verify';
  code?: string | { value: string; target: string };
  relatedInformation?: Array<{
    range: { startLine: number; startChar: number; endLine: number; endChar: number };
    message: string;
  }>;
  tags?: ('unnecessary' | 'deprecated')[];
}

// ============================================================================
// FACTORY FUNCTIONS
// ============================================================================

export function createVSCodeRecoveryAction(
  type: VSCodeRecoveryAction['type'],
  context: Record<string, unknown> = {}
): VSCodeRecoveryAction {
  const actions: Record<VSCodeRecoveryAction['type'], Omit<VSCodeRecoveryAction, 'type'>> = {
    RETRY: { label: 'Retry', description: 'Attempt the operation again', primary: true, command: 'synvid.retry' },
    REBASELINE: { label: 'Create New Baseline', description: 'Run a fresh baseline to update analysis', primary: true, command: 'synvid.baseline' },
    RECONNECT: { label: 'Reconnect to Daemon', description: 'Re-establish connection to the daemon', primary: true, command: 'synvid.reconnect' },
    REAUTH: { label: 'Re-authenticate', description: 'Regenerate loopback token and retry', primary: true, command: 'synvid.reauth' },
    CHECK_CONFIG: { label: 'Check Configuration', description: 'Verify autopsy.toml and invariants.yml', primary: false, command: 'synvid.openConfig' },
    REPORT_ISSUE: { label: 'Report Issue', description: 'File a bug report with diagnostic details', primary: false, command: 'synvid.reportIssue' },
    WAIT: { label: 'Wait and Retry', description: 'The operation may complete shortly', primary: false },
    MANUAL: { label: 'Manual Intervention Required', description: 'Requires user action outside the tool', primary: false },
  };
  return { type, ...actions[type] };
}

export function mapSeverityToVSCode(severity: 'HIGH' | 'MEDIUM' | 'LOW'): vscode.DiagnosticSeverity {
  switch (severity) {
    case 'HIGH': return vscode.DiagnosticSeverity.Error;
    case 'MEDIUM': return vscode.DiagnosticSeverity.Warning;
    default: return vscode.DiagnosticSeverity.Information;
  }
}

export function mapVerifySeverityToVSCode(severity: 'ERROR' | 'WARN' | 'INFO'): vscode.DiagnosticSeverity {
  switch (severity) {
    case 'ERROR': return vscode.DiagnosticSeverity.Error;
    case 'WARN': return vscode.DiagnosticSeverity.Warning;
    default: return vscode.DiagnosticSeverity.Information;
  }
}