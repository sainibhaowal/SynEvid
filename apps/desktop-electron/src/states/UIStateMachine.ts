// Phase 8: Electron UI State Machine
// Implements all 14 required UI states for Electron

import type { 
  UIState, 
  RepositoryViewModel, 
  EvidenceViewModel, 
  AnalysisError, 
  RecoveryAction,
  CoverageSummary,
} from '../viewmodels/types';
import { createRecoveryAction } from '../viewmodels/types';

export type ElectronUIEvent =
  | { type: 'APP_STARTING' }
  | { type: 'DAEMON_STARTING'; port: number }
  | { type: 'DAEMON_STARTED'; repo: RepositoryViewModel }
  | { type: 'DAEMON_FAILED'; error: string }
  | { type: 'REPOSITORY_SELECTED'; repo: RepositoryViewModel }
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
  | { type: 'RESULT_TRUNCATED'; operation: string; total: number; shown: number; nextCursor: string | null }
  | { type: 'RETRY_REQUESTED' }
  | { type: 'REBASELINE_REQUESTED' }
  | { type: 'RECONNECT_REQUESTED' }
  | { type: 'REAUTH_REQUESTED' };

export class ElectronUIStateMachine {
  private state: UIState = { kind: 'NO_REPOSITORY' };
  private listeners: Set<(state: UIState) => void> = new Set();

  getState(): UIState {
    return this.state;
  }

  subscribe(listener: (state: UIState) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  dispatch(event: ElectronUIEvent): UIState {
    this.state = this.transition(this.state, event);
    for (const listener of this.listeners) {
      listener(this.state);
    }
    return this.state;
  }

  private transition(state: UIState, event: ElectronUIEvent): UIState {
    // State-specific transitions - switch on state.kind first for proper narrowing
    switch (state.kind) {
      case 'NO_REPOSITORY':
        return this.fromNoRepository(state, event);

      case 'CONNECTING':
        return this.fromConnecting(state, event);

      case 'SCANNING':
        return this.fromScanning(state, event);

      case 'READY':
        return this.fromReady(state, event);

      case 'STALE':
        return this.fromStale(state, event);

      case 'RECONNECTING':
        return this.fromReconnecting(state, event);

      case 'PARTIAL_COVERAGE':
        return this.fromPartialCoverage(state, event);

      case 'UNKNOWN_BEHAVIOR':
        return this.fromUnknownBehavior(state, event);

      case 'FAILED_ANALYSIS':
        return this.fromFailedAnalysis(state, event);

      case 'UNAVAILABLE_DAEMON':
        return this.fromUnavailableDaemon(state, event);

      case 'EMPTY_RESULT':
        return this.fromEmptyResult(state, event);

      case 'AUTH_FAILURE':
        return this.fromAuthFailure(state, event);

      case 'CANCELLATION':
        return this.fromCancellation(state, event);

      case 'TRUNCATION':
        return this.fromTruncation(state, event);
    }
  }

  // ============================================================================
  // STATE-SPECIFIC TRANSITIONS
  // ============================================================================

  private fromNoRepository(_state: UIState, event: ElectronUIEvent): UIState {
    switch (event.type) {
      case 'APP_STARTING':
      case 'DAEMON_STARTING':
      case 'REPOSITORY_SELECTED':
        return { kind: 'CONNECTING', attempt: 1, maxAttempts: 3 };
      case 'DAEMON_FAILED':
        return {
          kind: 'FAILED_ANALYSIS',
          repo: { id: '', name: '', rootPath: '', activeBranch: '', headCommit: { oid: '', shortOid: '', message: '', author: '', timestamp: 0, parents: [] }, languages: [], lastBaseline: null, session: null, stats: { totalFiles: 0, totalSymbols: 0, totalEdges: 0, lastAnalysisDurationMs: 0, storageSizeBytes: 0 } },
          error: { code: 'DAEMON_START_FAILED', message: event.error, details: {}, operation: 'daemon_start', timestamp: Date.now(), isRetryable: true },
          recovery: createRecoveryAction('RETRY'),
        };
      default:
        return { kind: 'NO_REPOSITORY' };
    }
  }

  private fromConnecting(state: UIState & { kind: 'CONNECTING'; attempt: number; maxAttempts: number }, event: ElectronUIEvent): UIState {
    switch (event.type) {
      case 'DAEMON_STARTED':
        return { kind: 'SCANNING', progress: 0, stage: 'Initializing repository...' };
      case 'DAEMON_FAILED':
        if (state.attempt >= state.maxAttempts) {
          return {
            kind: 'FAILED_ANALYSIS',
            repo: { id: '', name: '', rootPath: '', activeBranch: '', headCommit: { oid: '', shortOid: '', message: '', author: '', timestamp: 0, parents: [] }, languages: [], lastBaseline: null, session: null, stats: { totalFiles: 0, totalSymbols: 0, totalEdges: 0, lastAnalysisDurationMs: 0, storageSizeBytes: 0 } },
            error: { code: 'DAEMON_START_FAILED', message: event.error, details: {}, operation: 'daemon_start', timestamp: Date.now(), isRetryable: true },
            recovery: createRecoveryAction('RETRY'),
          };
        }
        return { kind: 'CONNECTING', attempt: state.attempt + 1, maxAttempts: state.maxAttempts };
      default:
        return state;
    }
  }

  private fromScanning(state: UIState & { kind: 'SCANNING'; progress: number; stage: string }, event: ElectronUIEvent): UIState {
    switch (event.type) {
      case 'SCAN_PROGRESS':
        return { kind: 'SCANNING', progress: event.progress, stage: event.stage };
      case 'SCAN_COMPLETED':
        return { kind: 'READY', repo: event.repo, lastSync: Date.now() };
      case 'DAEMON_DISCONNECTED':
        return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: event.error };
      default:
        return state;
    }
  }

  private fromReady(state: UIState & { kind: 'READY'; repo: RepositoryViewModel; lastSync: number }, event: ElectronUIEvent): UIState {
    switch (event.type) {
      case 'DATA_STALE':
        return { kind: 'STALE', repo: event.repo, lastSync: state.lastSync, ageMs: event.ageMs };
      case 'DAEMON_DISCONNECTED':
        return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: event.error };
      case 'ANALYSIS_COMPLETED':
        if (event.coverage === 'partial') {
          return { kind: 'PARTIAL_COVERAGE', repo: state.repo, coverage: { verified: 0, partial: 1, unknown: 0, unavailable: 0, error: 0, total: 1, percentageVerified: 0 }, missing: [] };
        }
        if (event.coverage === 'unknown') {
          return { kind: 'UNKNOWN_BEHAVIOR', repo: state.repo, reason: 'Dynamic or unsupported constructs detected', affectedSymbols: [] };
        }
        return state;
      case 'ANALYSIS_FAILED':
        return { kind: 'FAILED_ANALYSIS', repo: state.repo, error: event.error, recovery: event.recovery };
      case 'EMPTY_RESULT':
        return { kind: 'EMPTY_RESULT', repo: state.repo, operation: event.operation, reason: event.reason };
      case 'RESULT_TRUNCATED':
        return { kind: 'TRUNCATION', repo: state.repo, operation: event.operation, total: event.total, shown: event.shown, nextCursor: event.nextCursor };
      case 'OPERATION_CANCELLED':
        return { kind: 'CANCELLATION', operation: event.operation, progress: event.progress, canRetry: event.canRetry };
      default:
        return state;
    }
  }

  private fromStale(state: UIState & { kind: 'STALE'; repo: RepositoryViewModel; lastSync: number; ageMs: number }, event: ElectronUIEvent): UIState {
    switch (event.type) {
      case 'SCAN_COMPLETED':
        return { kind: 'READY', repo: event.repo, lastSync: Date.now() };
      case 'DAEMON_DISCONNECTED':
        return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: event.error };
      case 'ANALYSIS_COMPLETED':
        if (event.coverage === 'partial') {
          return { kind: 'PARTIAL_COVERAGE', repo: state.repo, coverage: { verified: 0, partial: 1, unknown: 0, unavailable: 0, error: 0, total: 1, percentageVerified: 0 }, missing: [] };
        }
        if (event.coverage === 'unknown') {
          return { kind: 'UNKNOWN_BEHAVIOR', repo: state.repo, reason: 'Dynamic or unsupported constructs detected', affectedSymbols: [] };
        }
        return { kind: 'READY', repo: state.repo, lastSync: Date.now() };
      case 'ANALYSIS_FAILED':
        return { kind: 'FAILED_ANALYSIS', repo: state.repo, error: event.error, recovery: event.recovery };
      case 'EMPTY_RESULT':
        return { kind: 'EMPTY_RESULT', repo: state.repo, operation: event.operation, reason: event.reason };
      case 'RESULT_TRUNCATED':
        return { kind: 'TRUNCATION', repo: state.repo, operation: event.operation, total: event.total, shown: event.shown, nextCursor: event.nextCursor };
      case 'OPERATION_CANCELLED':
        return { kind: 'CANCELLATION', operation: event.operation, progress: event.progress, canRetry: event.canRetry };
      default:
        return state;
    }
  }

  private fromReconnecting(state: UIState & { kind: 'RECONNECTING'; attempt: number; maxAttempts: number; lastError: string }, event: ElectronUIEvent): UIState {
    switch (event.type) {
      case 'DAEMON_STARTED':
        return { kind: 'SCANNING', progress: 0, stage: 'Reconnecting...' };
      case 'DAEMON_DISCONNECTED':
        if (state.attempt >= state.maxAttempts) {
          return { kind: 'UNAVAILABLE_DAEMON', lastKnownState: null, retryInMs: 5000 };
        }
        return { kind: 'RECONNECTING', attempt: state.attempt + 1, maxAttempts: state.maxAttempts, lastError: event.error };
      case 'RECONNECT_REQUESTED':
        return { kind: 'RECONNECTING', attempt: 1, maxAttempts: state.maxAttempts, lastError: state.lastError };
      default:
        return state;
    }
  }

  private fromPartialCoverage(state: UIState & { kind: 'PARTIAL_COVERAGE'; repo: RepositoryViewModel; coverage: CoverageSummary; missing: string[] }, event: ElectronUIEvent): UIState {
    switch (event.type) {
      case 'ANALYSIS_COMPLETED':
        if (event.coverage === 'verified') {
          return { kind: 'READY', repo: state.repo, lastSync: Date.now() };
        }
        return state;
      case 'DAEMON_DISCONNECTED':
        return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: event.error };
      case 'ANALYSIS_FAILED':
        return { kind: 'FAILED_ANALYSIS', repo: state.repo, error: event.error, recovery: event.recovery };
      case 'EMPTY_RESULT':
        return { kind: 'EMPTY_RESULT', repo: state.repo, operation: event.operation, reason: event.reason };
      case 'RESULT_TRUNCATED':
        return { kind: 'TRUNCATION', repo: state.repo, operation: event.operation, total: event.total, shown: event.shown, nextCursor: event.nextCursor };
      case 'OPERATION_CANCELLED':
        return { kind: 'CANCELLATION', operation: event.operation, progress: event.progress, canRetry: event.canRetry };
      default:
        return state;
    }
  }

  private fromUnknownBehavior(state: UIState & { kind: 'UNKNOWN_BEHAVIOR'; repo: RepositoryViewModel; reason: string; affectedSymbols: string[] }, event: ElectronUIEvent): UIState {
    switch (event.type) {
      case 'ANALYSIS_COMPLETED':
        if (event.coverage === 'verified') {
          return { kind: 'READY', repo: state.repo, lastSync: Date.now() };
        }
        if (event.coverage === 'partial') {
          return { kind: 'PARTIAL_COVERAGE', repo: state.repo, coverage: { verified: 0, partial: 1, unknown: 0, unavailable: 0, error: 0, total: 1, percentageVerified: 0 }, missing: [] };
        }
        return state;
      case 'DAEMON_DISCONNECTED':
        return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: event.error };
      case 'ANALYSIS_FAILED':
        return { kind: 'FAILED_ANALYSIS', repo: state.repo, error: event.error, recovery: event.recovery };
      case 'EMPTY_RESULT':
        return { kind: 'EMPTY_RESULT', repo: state.repo, operation: event.operation, reason: event.reason };
      case 'RESULT_TRUNCATED':
        return { kind: 'TRUNCATION', repo: state.repo, operation: event.operation, total: event.total, shown: event.shown, nextCursor: event.nextCursor };
      case 'OPERATION_CANCELLED':
        return { kind: 'CANCELLATION', operation: event.operation, progress: event.progress, canRetry: event.canRetry };
      default:
        return state;
    }
  }

  private fromFailedAnalysis(state: UIState & { kind: 'FAILED_ANALYSIS'; repo: RepositoryViewModel; error: AnalysisError; recovery: RecoveryAction }, event: ElectronUIEvent): UIState {
    switch (event.type) {
      case 'RETRY_REQUESTED':
        return { kind: 'CONNECTING', attempt: 1, maxAttempts: 3 };
      case 'REBASELINE_REQUESTED':
        return { kind: 'SCANNING', progress: 0, stage: 'Creating new baseline...' };
      case 'RECONNECT_REQUESTED':
        return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: state.error.message };
      case 'DAEMON_DISCONNECTED':
        return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: event.error };
      default:
        return state;
    }
  }

  private fromUnavailableDaemon(state: UIState & { kind: 'UNAVAILABLE_DAEMON'; lastKnownState: UIState | null; retryInMs: number }, event: ElectronUIEvent): UIState {
    switch (event.type) {
      case 'RECONNECT_REQUESTED':
        return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: 'Daemon unavailable' };
      case 'DAEMON_STARTED':
        if (state.lastKnownState) {
          return state.lastKnownState;
        }
        return { kind: 'NO_REPOSITORY' };
      default:
        return state;
    }
  }

  private fromEmptyResult(state: UIState & { kind: 'EMPTY_RESULT'; repo: RepositoryViewModel; operation: string; reason: string }, event: ElectronUIEvent): UIState {
    switch (event.type) {
      case 'ANALYSIS_COMPLETED':
        if (event.coverage === 'verified') {
          return { kind: 'READY', repo: state.repo, lastSync: Date.now() };
        }
        if (event.coverage === 'partial') {
          return { kind: 'PARTIAL_COVERAGE', repo: state.repo, coverage: { verified: 0, partial: 1, unknown: 0, unavailable: 0, error: 0, total: 1, percentageVerified: 0 }, missing: [] };
        }
        return { kind: 'UNKNOWN_BEHAVIOR', repo: state.repo, reason: 'Dynamic or unsupported constructs detected', affectedSymbols: [] };
      case 'DAEMON_DISCONNECTED':
        return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: event.error };
      case 'RETRY_REQUESTED':
        return { kind: 'SCANNING', progress: 0, stage: 'Retrying...' };
      default:
        return state;
    }
  }

  private fromAuthFailure(state: UIState & { kind: 'AUTH_FAILURE'; error: any; recovery: RecoveryAction }, event: ElectronUIEvent): UIState {
    switch (event.type) {
      case 'REAUTH_REQUESTED':
        return { kind: 'CONNECTING', attempt: 1, maxAttempts: 3 };
      default:
        return state;
    }
  }

  private fromCancellation(state: UIState & { kind: 'CANCELLATION'; operation: string; progress: number; canRetry: boolean }, event: ElectronUIEvent): UIState {
    switch (event.type) {
      case 'RETRY_REQUESTED':
        return { kind: 'SCANNING', progress: 0, stage: 'Retrying...' };
      case 'DAEMON_DISCONNECTED':
        return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: event.error };
      default:
        return state;
    }
  }

  private fromTruncation(state: UIState & { kind: 'TRUNCATION'; repo: RepositoryViewModel; operation: string; total: number; shown: number; nextCursor: string | null }, event: ElectronUIEvent): UIState {
    switch (event.type) {
      case 'ANALYSIS_COMPLETED':
        if (event.coverage === 'verified') {
          return { kind: 'READY', repo: state.repo, lastSync: Date.now() };
        }
        return state;
      case 'DAEMON_DISCONNECTED':
        return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: event.error };
      default:
        return state;
    }
  }
}

// Singleton for Electron app
export const electronUIStateMachine = new ElectronUIStateMachine();