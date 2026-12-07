// Phase 8: VS Code Extension UI State Machine
// Implements all 14 required UI states for VS Code

import {
  VSCodeUIState,
  VSCodeRepositoryViewModel,
  VSCodeAnalysisError,
  VSCodeRecoveryAction,
  createVSCodeRecoveryAction,
} from '../viewmodels/types';

export type VSCodeUIEvent =
  | { type: 'WORKSPACE_OPENED'; repo: VSCodeRepositoryViewModel }
  | { type: 'DAEMON_CONNECTING'; attempt: number; maxAttempts: number }
  | { type: 'DAEMON_CONNECTED'; repo: VSCodeRepositoryViewModel }
  | { type: 'SCAN_STARTED'; stage: string }
  | { type: 'SCAN_PROGRESS'; progress: number; stage: string }
  | { type: 'SCAN_COMPLETED'; repo: VSCodeRepositoryViewModel }
  | { type: 'DATA_STALE'; repo: VSCodeRepositoryViewModel; ageMs: number }
  | { type: 'DAEMON_DISCONNECTED'; error: string }
  | { type: 'RECONNECTING'; attempt: number; maxAttempts: number; lastError: string }
  | { type: 'ANALYSIS_COMPLETED'; coverage: 'verified' | 'partial' | 'unknown' }
  | { type: 'ANALYSIS_FAILED'; error: VSCodeAnalysisError; recovery: VSCodeRecoveryAction }
  | { type: 'DAEMON_UNAVAILABLE'; lastState: VSCodeUIState | null; retryInMs: number }
  | { type: 'EMPTY_RESULT'; operation: string; reason: string }
  | { type: 'AUTH_FAILED'; error: any; recovery: VSCodeRecoveryAction }
  | { type: 'OPERATION_CANCELLED'; operation: string; progress: number; canRetry: boolean }
  | { type: 'RESULT_TRUNCATED'; total: number; shown: number; nextCursor: string | null }
  | { type: 'RETRY_REQUESTED' }
  | { type: 'REBASELINE_REQUESTED' }
  | { type: 'RECONNECT_REQUESTED' }
  | { type: 'REAUTH_REQUESTED' };

export class VSCodeUIStateMachine {
  private state: VSCodeUIState = { kind: 'NO_REPOSITORY' };
  private listeners: Set<(state: VSCodeUIState) => void> = new Set();

  constructor() {}

  getState(): VSCodeUIState {
    return this.state;
  }

  subscribe(listener: (state: VSCodeUIState) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  dispatch(event: VSCodeUIEvent): VSCodeUIState {
    this.state = this.transition(this.state, event);
    for (const listener of this.listeners) {
      listener(this.state);
    }
    return this.state;
  }

  private transition(state: VSCodeUIState, event: VSCodeUIEvent): VSCodeUIState {
    // Global transitions
    switch (event.type) {
      case 'DAEMON_UNAVAILABLE':
        return { kind: 'UNAVAILABLE_DAEMON', lastKnownState: state, retryInMs: event.retryInMs };
      case 'AUTH_FAILED':
        return { kind: 'AUTH_FAILURE', error: event.error, recovery: event.recovery };
      case 'OPERATION_CANCELLED':
        return { kind: 'CANCELLATION', operation: event.operation, progress: event.progress, canRetry: event.canRetry };
    }

    // State-specific
    switch (state.kind) {
      case 'NO_REPOSITORY':
        if (event.type === 'WORKSPACE_OPENED') {
          return { kind: 'CONNECTING', attempt: 1, maxAttempts: 3 };
        }
        return state;

      case 'CONNECTING':
        if (event.type === 'DAEMON_CONNECTED') {
          return { kind: 'SCANNING', progress: 0, stage: 'Initializing...' };
        }
        if (event.type === 'DAEMON_DISCONNECTED') {
          if (state.attempt >= state.maxAttempts) {
            return {
              kind: 'FAILED_ANALYSIS',
              repo: { id: '', name: '', workspaceFolder: '', activeBranch: '', headCommit: '', languages: [], lastBaseline: null, stats: { totalFiles: 0, totalSymbols: 0, totalEdges: 0, lastAnalysisDurationMs: 0 } },
              error: { code: 'CONNECTION_FAILED', message: event.error, details: {}, operation: 'connect', timestamp: Date.now(), isRetryable: true },
              recovery: createVSCodeRecoveryAction('RECONNECT'),
            };
          }
          return { kind: 'CONNECTING', attempt: state.attempt + 1, maxAttempts: state.maxAttempts };
        }
        return state;

      case 'SCANNING':
        if (event.type === 'SCAN_PROGRESS') {
          return { kind: 'SCANNING', progress: event.progress, stage: event.stage };
        }
        if (event.type === 'SCAN_COMPLETED') {
          return { kind: 'READY', repo: event.repo, lastSync: Date.now() };
        }
        if (event.type === 'DAEMON_DISCONNECTED') {
          return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: event.error };
        }
        return state;

      case 'READY':
        if (event.type === 'DATA_STALE') {
          return { kind: 'STALE', repo: event.repo, lastSync: state.lastSync, ageMs: event.ageMs };
        }
        if (event.type === 'DAEMON_DISCONNECTED') {
          return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: event.error };
        }
        if (event.type === 'ANALYSIS_COMPLETED') {
          if (event.coverage === 'partial') {
            return { kind: 'PARTIAL_COVERAGE', repo: state.repo, coverage: { verified: 0, partial: 1, unknown: 0, unavailable: 0, error: 0, total: 1, percentageVerified: 0 }, missing: [] };
          }
          if (event.coverage === 'unknown') {
            return { kind: 'UNKNOWN_BEHAVIOR', repo: state.repo, reason: 'Dynamic or unsupported constructs detected', affectedSymbols: [] };
          }
          return state;
        }
        if (event.type === 'ANALYSIS_FAILED') {
          return { kind: 'FAILED_ANALYSIS', repo: state.repo, error: event.error, recovery: event.recovery };
        }
        if (event.type === 'EMPTY_RESULT') {
          return { kind: 'EMPTY_RESULT', repo: state.repo, operation: event.operation, reason: event.reason };
        }
        if (event.type === 'RESULT_TRUNCATED') {
          return { kind: 'TRUNCATION', repo: state.repo, operation: 'unknown', total: event.total, shown: event.shown, nextCursor: event.nextCursor };
        }
        return state;

      case 'STALE':
        if (event.type === 'SCAN_COMPLETED') {
          return { kind: 'READY', repo: event.repo, lastSync: Date.now() };
        }
        if (event.type === 'DAEMON_DISCONNECTED') {
          return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: event.error };
        }
        return state;

      case 'RECONNECTING':
        if (event.type === 'DAEMON_CONNECTED') {
          return { kind: 'SCANNING', progress: 0, stage: 'Reconnecting...' };
        }
        if (event.type === 'DAEMON_DISCONNECTED') {
          if (state.attempt >= state.maxAttempts) {
            return { kind: 'UNAVAILABLE_DAEMON', lastKnownState: null, retryInMs: 5000 };
          }
          return { kind: 'RECONNECTING', attempt: state.attempt + 1, maxAttempts: state.maxAttempts, lastError: event.error };
        }
        if (event.type === 'RECONNECT_REQUESTED') {
          return { kind: 'RECONNECTING', attempt: 1, maxAttempts: state.maxAttempts, lastError: state.lastError };
        }
        return state;

      case 'PARTIAL_COVERAGE':
      case 'UNKNOWN_BEHAVIOR':
        if (event.type === 'ANALYSIS_COMPLETED') {
          if (event.coverage === 'verified') {
            return { kind: 'READY', repo: state.repo, lastSync: Date.now() };
          }
          if (event.coverage === 'partial' && state.kind === 'UNKNOWN_BEHAVIOR') {
            return { kind: 'PARTIAL_COVERAGE', repo: state.repo, coverage: { verified: 0, partial: 1, unknown: 0, unavailable: 0, error: 0, total: 1, percentageVerified: 0 }, missing: [] };
          }
          return state;
        }
        if (event.type === 'DAEMON_DISCONNECTED') {
          return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: event.error };
        }
        if (event.type === 'ANALYSIS_FAILED') {
          return { kind: 'FAILED_ANALYSIS', repo: state.repo, error: event.error, recovery: event.recovery };
        }
        return state;

      case 'FAILED_ANALYSIS':
        if (event.type === 'RETRY_REQUESTED') return { kind: 'CONNECTING', attempt: 1, maxAttempts: 3 };
        if (event.type === 'REBASELINE_REQUESTED') return { kind: 'SCANNING', progress: 0, stage: 'Creating new baseline...' };
        if (event.type === 'RECONNECT_REQUESTED') return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: state.error.message };
        return state;

      case 'UNAVAILABLE_DAEMON':
        if (event.type === 'RECONNECT_REQUESTED') return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: 'Daemon unavailable' };
        if (event.type === 'DAEMON_CONNECTED') return state.lastKnownState ?? { kind: 'NO_REPOSITORY' };
        return state;

      case 'EMPTY_RESULT':
        if (event.type === 'RETRY_REQUESTED') return { kind: 'SCANNING', progress: 0, stage: 'Retrying...' };
        return state;

      case 'AUTH_FAILURE':
        if (event.type === 'REAUTH_REQUESTED') return { kind: 'CONNECTING', attempt: 1, maxAttempts: 3 };
        return state;

      case 'CANCELLATION':
        if (event.type === 'RETRY_REQUESTED') return { kind: 'SCANNING', progress: 0, stage: 'Retrying...' };
        return state;

      case 'TRUNCATION':
        return state;
    }
  }
}

// Singleton for extension
export const vscodeUIStateMachine = new VSCodeUIStateMachine();