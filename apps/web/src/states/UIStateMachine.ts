// Phase 8: UI State Machine
// Implements all 14 required UI states with proper transitions
// Pure, deterministic, fully testable

import type {
  UIState,
  RepositoryViewModel,
  EvidenceViewModel,
  AnalysisError,
  RecoveryAction,
  CoverageSummary,
  AffectedElementsViewModel,
} from '../viewmodels/types';
import { createRecoveryAction, computeCoverageSummary } from '../viewmodels/factory';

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
// STATE MACHINE
// ============================================================================

export class UIStateMachine {
  private state: UIState = { kind: 'NO_REPOSITORY' };
  private listeners: Set<(state: UIState) => void> = new Set();
  private history: UIState[] = [];

  constructor(initialState: UIState = { kind: 'NO_REPOSITORY' }) {
    this.state = initialState;
  }

  getState(): UIState {
    return this.state;
  }

  subscribe(listener: (state: UIState) => void): () => void {
    this.listeners.add(listener);
    return () => this.listeners.delete(listener);
  }

  dispatch(event: UIEvent): UIState {
    const previousState = this.state;
    this.state = this.transition(this.state, event);
    this.history.push(previousState);
    if (this.history.length > 50) this.history.shift();

    // Notify listeners
    for (const listener of this.listeners) {
      listener(this.state);
    }

    return this.state;
  }

  private transition(state: UIState, event: UIEvent): UIState {
    // Global transitions that apply from any state
    switch (event.type) {
      case 'DAEMON_UNAVAILABLE':
        return { kind: 'UNAVAILABLE_DAEMON', lastKnownState: state, retryInMs: event.retryInMs };

      case 'AUTH_FAILED':
        return { kind: 'AUTH_FAILURE', error: event.error, recovery: event.recovery };

      case 'OPERATION_CANCELLED':
        return { kind: 'CANCELLATION', operation: event.operation, progress: event.progress, canRetry: event.canRetry };
    }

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

  private fromNoRepository(_state: UIState, event: UIEvent): UIState {
    switch (event.type) {
      case 'REPOSITORY_SELECTED':
        return { kind: 'CONNECTING', attempt: 1, maxAttempts: 3 };
      default:
        return { kind: 'NO_REPOSITORY' };
    }
  }

  private fromConnecting(state: UIState & { kind: 'CONNECTING'; attempt: number; maxAttempts: number }, event: UIEvent): UIState {
    switch (event.type) {
      case 'DAEMON_CONNECTED':
        return { kind: 'SCANNING', progress: 0, stage: 'Initializing...' };
      case 'DAEMON_DISCONNECTED':
        if (state.attempt >= state.maxAttempts) {
          return {
            kind: 'FAILED_ANALYSIS',
            repo: { id: '', name: '', rootPath: '', activeBranch: '', headCommit: { oid: '', shortOid: '', message: '', author: '', timestamp: 0, parents: [] }, languages: [], lastBaseline: null, session: null, stats: { totalFiles: 0, totalSymbols: 0, totalEdges: 0, lastAnalysisDurationMs: 0, storageSizeBytes: 0 } },
            error: { code: 'CONNECTION_FAILED', message: event.error, details: {}, operation: 'connect', timestamp: Date.now(), isRetryable: true },
            recovery: createRecoveryAction('RECONNECT'),
          };
        }
        return { kind: 'CONNECTING', attempt: state.attempt + 1, maxAttempts: state.maxAttempts };
      default:
        return state;
    }
  }

  private fromScanning(state: UIState & { kind: 'SCANNING'; progress: number; stage: string }, event: UIEvent): UIState {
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

  private fromReady(state: UIState & { kind: 'READY'; repo: RepositoryViewModel; lastSync: number }, event: UIEvent): UIState {
    switch (event.type) {
      case 'DATA_STALE':
        return { kind: 'STALE', repo: event.repo, lastSync: state.lastSync, ageMs: event.ageMs };
      case 'DAEMON_DISCONNECTED':
        return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: event.error };
      case 'ANALYSIS_COMPLETED':
        if (event.coverage === 'partial') {
          const coverageSummary = computeCoverageSummary(event.evidence);
          return { kind: 'PARTIAL_COVERAGE', repo: state.repo, coverage: coverageSummary, missing: event.evidence.gaps.map(g => g.description) };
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
        return { kind: 'TRUNCATION', repo: state.repo, operation: 'unknown', total: event.total, shown: event.shown, nextCursor: event.nextCursor };
      case 'OPERATION_CANCELLED':
        return { kind: 'CANCELLATION', operation: event.operation, progress: event.progress, canRetry: event.canRetry };
      default:
        return state;
    }
  }

  private fromStale(state: UIState & { kind: 'STALE'; repo: RepositoryViewModel; lastSync: number; ageMs: number }, event: UIEvent): UIState {
    switch (event.type) {
      case 'SCAN_COMPLETED':
        return { kind: 'READY', repo: event.repo, lastSync: Date.now() };
      case 'DAEMON_DISCONNECTED':
        return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: event.error };
      case 'ANALYSIS_COMPLETED':
        if (event.coverage === 'partial') {
          const coverageSummary = computeCoverageSummary(event.evidence);
          return { kind: 'PARTIAL_COVERAGE', repo: state.repo, coverage: coverageSummary, missing: event.evidence.gaps.map(g => g.description) };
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
        return { kind: 'TRUNCATION', repo: state.repo, operation: 'unknown', total: event.total, shown: event.shown, nextCursor: event.nextCursor };
      case 'OPERATION_CANCELLED':
        return { kind: 'CANCELLATION', operation: event.operation, progress: event.progress, canRetry: event.canRetry };
      default:
        return state;
    }
  }

  private fromReconnecting(state: UIState & { kind: 'RECONNECTING'; attempt: number; maxAttempts: number; lastError: string }, event: UIEvent): UIState {
    switch (event.type) {
      case 'DAEMON_CONNECTED':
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

  private fromPartialCoverage(state: UIState & { kind: 'PARTIAL_COVERAGE'; repo: RepositoryViewModel; coverage: any; missing: string[] }, event: UIEvent): UIState {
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
        return { kind: 'TRUNCATION', repo: state.repo, operation: 'unknown', total: event.total, shown: event.shown, nextCursor: event.nextCursor };
      case 'OPERATION_CANCELLED':
        return { kind: 'CANCELLATION', operation: event.operation, progress: event.progress, canRetry: event.canRetry };
      default:
        return state;
    }
  }

  private fromUnknownBehavior(state: UIState & { kind: 'UNKNOWN_BEHAVIOR'; repo: RepositoryViewModel; reason: string; affectedSymbols: string[] }, event: UIEvent): UIState {
    switch (event.type) {
      case 'ANALYSIS_COMPLETED':
        if (event.coverage === 'verified') {
          return { kind: 'READY', repo: state.repo, lastSync: Date.now() };
        }
        if (event.coverage === 'partial') {
          const coverageSummary = computeCoverageSummary(event.evidence);
          return { kind: 'PARTIAL_COVERAGE', repo: state.repo, coverage: coverageSummary, missing: event.evidence.gaps.map(g => g.description) };
        }
        return state;
      case 'DAEMON_DISCONNECTED':
        return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: event.error };
      case 'ANALYSIS_FAILED':
        return { kind: 'FAILED_ANALYSIS', repo: state.repo, error: event.error, recovery: event.recovery };
      case 'EMPTY_RESULT':
        return { kind: 'EMPTY_RESULT', repo: state.repo, operation: event.operation, reason: event.reason };
      case 'RESULT_TRUNCATED':
        return { kind: 'TRUNCATION', repo: state.repo, operation: 'unknown', total: event.total, shown: event.shown, nextCursor: event.nextCursor };
      case 'OPERATION_CANCELLED':
        return { kind: 'CANCELLATION', operation: event.operation, progress: event.progress, canRetry: event.canRetry };
      default:
        return state;
    }
  }

  private fromFailedAnalysis(state: UIState & { kind: 'FAILED_ANALYSIS'; repo: RepositoryViewModel; error: AnalysisError; recovery: RecoveryAction }, event: UIEvent): UIState {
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

  private fromUnavailableDaemon(state: UIState & { kind: 'UNAVAILABLE_DAEMON'; lastKnownState: UIState | null; retryInMs: number }, event: UIEvent): UIState {
    switch (event.type) {
      case 'RECONNECT_REQUESTED':
        return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: 'Daemon unavailable' };
      case 'DAEMON_CONNECTED':
        if (state.lastKnownState) {
          return state.lastKnownState;
        }
        return { kind: 'NO_REPOSITORY' };
      default:
        return state;
    }
  }

  private fromEmptyResult(state: UIState & { kind: 'EMPTY_RESULT'; repo: RepositoryViewModel; operation: string; reason: string }, event: UIEvent): UIState {
    switch (event.type) {
      case 'ANALYSIS_COMPLETED':
        if (event.coverage === 'verified') {
          return { kind: 'READY', repo: state.repo, lastSync: Date.now() };
        }
        if (event.coverage === 'partial') {
          const coverageSummary = computeCoverageSummary(event.evidence);
          return { kind: 'PARTIAL_COVERAGE', repo: state.repo, coverage: coverageSummary, missing: event.evidence.gaps.map(g => g.description) };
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

  private fromAuthFailure(state: UIState & { kind: 'AUTH_FAILURE'; error: any; recovery: RecoveryAction }, event: UIEvent): UIState {
    switch (event.type) {
      case 'REAUTH_REQUESTED':
        return { kind: 'CONNECTING', attempt: 1, maxAttempts: 3 };
      default:
        return state;
    }
  }

  private fromCancellation(state: UIState & { kind: 'CANCELLATION'; operation: string; progress: number; canRetry: boolean }, event: UIEvent): UIState {
    switch (event.type) {
      case 'RETRY_REQUESTED':
        return { kind: 'SCANNING', progress: 0, stage: 'Retrying...' };
      case 'DAEMON_DISCONNECTED':
        return { kind: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: event.error };
      default:
        return state;
    }
  }

  private fromTruncation(state: UIState & { kind: 'TRUNCATION'; repo: RepositoryViewModel; operation: string; total: number; shown: number; nextCursor: string | null }, event: UIEvent): UIState {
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

// ============================================================================
// REACT HOOK (for Web client)
// ============================================================================

import { useState, useEffect, useCallback } from 'react';

export function useUIStateMachine(initialState: UIState = { kind: 'NO_REPOSITORY' }) {
  const [machine] = useState(() => new UIStateMachine(initialState));
  const [state, setState] = useState<UIState>(initialState);

  useEffect(() => {
    return machine.subscribe(setState);
  }, [machine]);

  const dispatch = useCallback((event: UIEvent) => {
    machine.dispatch(event);
  }, [machine]);

  return { state, dispatch, machine };
}

// ============================================================================
// UTILITY: STATE PREDICATES
// ============================================================================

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

function isCancellationState(state: UIState): state is UIState & { kind: 'CANCELLATION'; operation: string; progress: number; canRetry: boolean } {
  return state.kind === 'CANCELLATION';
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
      return isCancellationState(state) && state.canRetry ? [createRecoveryAction('RETRY', { operation: state.operation })] : [];
    case 'STALE':
      return [createRecoveryAction('RETRY', { operation: 'refresh' })];
    case 'PARTIAL_COVERAGE':
      return [createRecoveryAction('CHECK_CONFIG', { operation: 'coverage' })];
    default:
      return [];
  }
}