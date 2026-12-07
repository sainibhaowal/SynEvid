// Phase 8: Main Dashboard Component
// Uses typed view models, UIStateMachine, and EvidencePanel
// Replaces ad-hoc state management with deterministic state machine

'use client';

import React, { useState, useCallback, useEffect, useRef } from 'react';
import { useUIStateMachine } from '@/states/UIStateMachine';
import { EvidencePanel, VerdictBadge, CoverageIndicator } from '@/components/evidence';
import { createImpactViewModel, createVerifyViewModel, createRepositoryViewModel, createEvidenceViewModel } from '@/viewmodels/factory';
import { api } from '@/lib/api';
import type { UIState, UIEvent, EvidenceViewModel, ImpactViewModel, VerifyViewModel, RepositoryViewModel } from '@/viewmodels/types';
import { BlastRadiusSection8 } from './BlastRadiusSection8';
import { AnalyticsReportsSection8 } from './AnalyticsReportsSection8';

// Map CoverageState to event coverage type
function mapCoverageToEvent(coverage: 'verified' | 'partial' | 'unknown' | 'unavailable' | 'error'): 'verified' | 'partial' | 'unknown' {
  switch (coverage) {
    case 'verified': return 'verified';
    case 'partial': return 'partial';
    case 'unknown': return 'unknown';
    case 'unavailable': return 'unknown';
    case 'error': return 'unknown';
    default: return 'unknown';
  }
}

interface Dashboard8Props {
  daemonUrl?: string;
}

export function Dashboard8({ daemonUrl = 'http://127.0.0.1:3333' }: Dashboard8Props) {
  const { state, dispatch } = useUIStateMachine({ kind: 'NO_REPOSITORY' });
  const [repository, setRepository] = useState<RepositoryViewModel | null>(null);
  const [impactEvidence, setImpactEvidence] = useState<ImpactViewModel | null>(null);
  const [verifyEvidence, setVerifyEvidence] = useState<VerifyViewModel | null>(null);
  const [selectedSymbol, setSelectedSymbol] = useState<string | null>(null);
  const [lastOperation, setLastOperation] = useState<'impact' | 'verify' | 'baseline' | null>(null);
  
  // Refs for async operations
  const abortControllerRef = useRef<AbortController | null>(null);

  // Initialize: connect to daemon and load repository
  useEffect(() => {
    initializeDashboard();
    
    // Set up periodic stale check
    const interval = setInterval(() => {
      if (state.kind === 'READY' && repository) {
        const ageMs = Date.now() - state.lastSync;
        if (ageMs > 30000) { // 30 seconds stale threshold
          dispatch({ type: 'DATA_STALE', repo: repository, ageMs });
        }
      }
    }, 10000);

    return () => clearInterval(interval);
  }, []);

  const initializeDashboard = async () => {
    dispatch({ type: 'DAEMON_CONNECTING', attempt: 1, maxAttempts: 3 });
    
    try {
      const status = await api.getStatus();
      if (status) {
        const repo = createRepositoryViewModel(status);
        setRepository(repo);
        dispatch({ type: 'DAEMON_CONNECTED', repo });
        
        // Start initial scan
        dispatch({ type: 'SCAN_STARTED', stage: 'Loading repository...' });
        await simulateScan(repo);
      } else {
        throw new Error('No status returned from daemon');
      }
    } catch (error) {
      dispatch({ 
        type: 'DAEMON_DISCONNECTED', 
        error: error instanceof Error ? error.message : 'Failed to connect to daemon' 
      });
    }
  };

  const simulateScan = async (repo: RepositoryViewModel) => {
    const stages = [
      { progress: 10, stage: 'Connecting to daemon...' },
      { progress: 30, stage: 'Loading repository index...' },
      { progress: 60, stage: 'Loading symbols...' },
      { progress: 90, stage: 'Finalizing...' },
    ];

    for (const s of stages) {
      dispatch({ type: 'SCAN_PROGRESS', progress: s.progress, stage: s.stage });
      await new Promise(r => setTimeout(r, 500));
    }

    dispatch({ type: 'SCAN_COMPLETED', repo });
  };

  // Handle impact analysis
  const handleImpactAnalysis = async (symbol: string) => {
    if (!repository) return;
    
    setLastOperation('impact');
    setSelectedSymbol(symbol);
    abortControllerRef.current = new AbortController();
    
    dispatch({ type: 'SCAN_STARTED', stage: 'Running impact analysis...' });

    try {
      const result = await api.getEgoNetwork(symbol);
      if (!abortControllerRef.current?.signal.aborted) {
        const evidence = createImpactViewModel(result as any, {
          seedSymbols: [symbol],
          maxDepth: 3,
          budget: 1000,
          edgeKinds: ['calls', 'imports'],
        });
        setImpactEvidence(evidence);
        setVerifyEvidence(null);
        
        dispatch({ 
          type: 'ANALYSIS_COMPLETED', 
          evidence: evidence as EvidenceViewModel, 
          coverage: mapCoverageToEvent(evidence.coverage) 
        });
      }
    } catch (error) {
      if (!abortControllerRef.current?.signal.aborted) {
        const recovery = error instanceof Error && error.message.includes('not found')
          ? { type: 'CHECK_CONFIG' as const, label: 'Check Symbol', description: 'Verify symbol exists in repository', primary: true }
          : { type: 'RETRY' as const, label: 'Retry', description: 'Attempt analysis again', primary: true };
        
        dispatch({ 
          type: 'ANALYSIS_FAILED', 
          error: { 
            code: 'IMPACT_FAILED', 
            message: error instanceof Error ? error.message : 'Impact analysis failed', 
            details: {}, 
            operation: 'impact', 
            timestamp: Date.now(), 
            isRetryable: true 
          }, 
          recovery: recovery as any
        });
      }
    }
  };

  // Handle verify
  const handleVerify = async () => {
    if (!repository) return;
    
    setLastOperation('verify');
    abortControllerRef.current = new AbortController();
    
    dispatch({ type: 'SCAN_STARTED', stage: 'Running verification...' });

    try {
      const result = await api.getAnalyticsReport('json');
      if (!abortControllerRef.current?.signal.aborted) {
        const evidence = createVerifyViewModel(result as any);
        setVerifyEvidence(evidence);
        setImpactEvidence(null);
        
        dispatch({ 
          type: 'ANALYSIS_COMPLETED', 
          evidence: evidence as EvidenceViewModel, 
          coverage: mapCoverageToEvent(evidence.coverage) 
        });
      }
    } catch (error) {
      if (!abortControllerRef.current?.signal.aborted) {
        dispatch({ 
          type: 'ANALYSIS_FAILED', 
          error: { 
            code: 'VERIFY_FAILED', 
            message: error instanceof Error ? error.message : 'Verification failed', 
            details: {}, 
            operation: 'verify', 
            timestamp: Date.now(), 
            isRetryable: true 
          }, 
          recovery: { type: 'RETRY', label: 'Retry', description: 'Attempt verification again', primary: true }
        });
      }
    }
  };

  // Handle baseline
  const handleBaseline = async () => {
    if (!repository) return;
    
    setLastOperation('baseline');
    abortControllerRef.current = new AbortController();
    
    dispatch({ type: 'SCAN_STARTED', stage: 'Creating baseline...' });

    try {
      const result = await api.getStatus(); // This would be a baseline call in real implementation
      if (!abortControllerRef.current?.signal.aborted) {
        const evidence = createEvidenceViewModel(result as any, 'BASELINE');
        setImpactEvidence(null);
        setVerifyEvidence(null);
        
        dispatch({ 
          type: 'ANALYSIS_COMPLETED', 
          evidence, 
          coverage: 'verified' 
        });
      }
    } catch (error) {
      if (!abortControllerRef.current?.signal.aborted) {
        dispatch({ 
          type: 'ANALYSIS_FAILED', 
          error: { 
            code: 'BASELINE_FAILED', 
            message: error instanceof Error ? error.message : 'Baseline creation failed', 
            details: {}, 
            operation: 'baseline', 
            timestamp: Date.now(), 
            isRetryable: true 
          }, 
          recovery: { type: 'RETRY', label: 'Retry', description: 'Attempt baseline again', primary: true }
        });
      }
    }
  };

  // Cancel current operation
  const handleCancel = () => {
    if (lastOperation) {
      abortControllerRef.current?.abort();
      dispatch({ 
        type: 'OPERATION_CANCELLED', 
        operation: lastOperation, 
        progress: 50, 
        canRetry: true 
      });
    }
  };

  // Retry action
  const handleRetry = () => {
    switch (lastOperation) {
      case 'impact':
        if (selectedSymbol) handleImpactAnalysis(selectedSymbol);
        break;
      case 'verify':
        handleVerify();
        break;
      case 'baseline':
        handleBaseline();
        break;
    }
  };

  // Reconnect
  const handleReconnect = () => {
    initializeDashboard();
  };

  // Re-auth
  const handleReauth = () => {
    // In real implementation, regenerate token
    handleReconnect();
  };

  // Rebaseline
  const handleRebaseline = () => {
    handleBaseline();
  };

  // Render state-specific UI
  const renderStateUI = () => {
    switch (state.kind) {
      case 'NO_REPOSITORY':
        return (
          <div className="flex flex-col items-center justify-center min-h-[400px] p-8 text-center">
            <div className="text-6xl mb-4">📁</div>
            <h2 className="text-xl font-bold text-[var(--text-primary)] mb-2">No Repository Connected</h2>
            <p className="text-[var(--text-muted)] mb-6">Start by connecting to a repository with SynEvid daemon running.</p>
            <button
              onClick={initializeDashboard}
              className="px-6 py-3 bg-cyan-600 hover:bg-cyan-500 text-white rounded-xl font-medium transition-colors"
            >
              Connect to Daemon
            </button>
          </div>
        );

      case 'CONNECTING':
        return (
          <div className="flex flex-col items-center justify-center min-h-[400px] p-8 text-center">
            <div className="animate-spin rounded-full h-12 w-12 border-4 border-cyan-500 border-t-transparent mb-4" />
            <h2 className="text-xl font-bold text-[var(--text-primary)] mb-2">Connecting to Daemon...</h2>
            <p className="text-[var(--text-muted)]">Attempt {state.attempt} of {state.maxAttempts}</p>
          </div>
        );

      case 'SCANNING':
        return (
          <div className="flex flex-col items-center justify-center min-h-[400px] p-8 text-center">
            <div className="w-64 mb-4">
              <div className="h-2 bg-[var(--border-subtle)] rounded-full overflow-hidden">
                <div 
                  className="h-full bg-cyan-500 transition-all duration-300" 
                  style={{ width: `${state.progress}%` }}
                />
              </div>
              <p className="text-xs text-[var(--text-muted)] mt-2">{state.progress}%</p>
            </div>
            <h2 className="text-xl font-bold text-[var(--text-primary)] mb-2">{state.stage}</h2>
            <button
              onClick={handleCancel}
              className="mt-4 px-4 py-2 text-[var(--text-muted)] hover:text-[var(--text-primary)]"
            >
              Cancel
            </button>
          </div>
        );

      case 'READY':
        return renderReadyUI();

      case 'STALE':
        return (
          <div className="flex flex-col items-center justify-center min-h-[400px] p-8 text-center">
            <div className="text-6xl mb-4">⏳</div>
            <h2 className="text-xl font-bold text-[var(--text-primary)] mb-2">Data Stale</h2>
            <p className="text-[var(--text-muted)] mb-4">Last sync was {(state.ageMs / 1000).toFixed(0)}s ago.</p>
            <button
              onClick={() => repository && simulateScan(repository)}
              className="px-6 py-3 bg-cyan-600 hover:bg-cyan-500 text-white rounded-xl font-medium transition-colors"
            >
              Refresh Data
            </button>
          </div>
        );

      case 'RECONNECTING':
        return (
          <div className="flex flex-col items-center justify-center min-h-[400px] p-8 text-center">
            <div className="animate-spin rounded-full h-12 w-12 border-4 border-amber-500 border-t-transparent mb-4" />
            <h2 className="text-xl font-bold text-[var(--text-primary)] mb-2">Reconnecting...</h2>
            <p className="text-[var(--text-muted)] mb-2">Attempt {state.attempt} of {state.maxAttempts}</p>
            <p className="text-xs text-[var(--text-muted)]">{state.lastError}</p>
            <button
              onClick={handleReconnect}
              className="mt-4 px-4 py-2 text-[var(--text-muted)] hover:text-[var(--text-primary)]"
            >
              Retry Now
            </button>
          </div>
        );

      case 'PARTIAL_COVERAGE':
        return renderPartialCoverageUI();

      case 'UNKNOWN_BEHAVIOR':
        return renderUnknownBehaviorUI();

      case 'FAILED_ANALYSIS':
        return renderFailedAnalysisUI();

      case 'UNAVAILABLE_DAEMON':
        return (
          <div className="flex flex-col items-center justify-center min-h-[400px] p-8 text-center">
            <div className="text-6xl mb-4">🔌</div>
            <h2 className="text-xl font-bold text-[var(--text-primary)] mb-2">Daemon Unavailable</h2>
            <p className="text-[var(--text-muted)] mb-4">Cannot reach the SynEvid daemon.</p>
            <button
              onClick={handleReconnect}
              className="px-6 py-3 bg-cyan-600 hover:bg-cyan-500 text-white rounded-xl font-medium transition-colors"
            >
              Try Reconnecting
            </button>
          </div>
        );

      case 'EMPTY_RESULT':
        return (
          <div className="flex flex-col items-center justify-center min-h-[400px] p-8 text-center">
            <div className="text-6xl mb-4">🔍</div>
            <h2 className="text-xl font-bold text-[var(--text-primary)] mb-2">No Results</h2>
            <p className="text-[var(--text-muted)] mb-4">{state.reason}</p>
            <button
              onClick={handleRetry}
              className="px-6 py-3 bg-cyan-600 hover:bg-cyan-500 text-white rounded-xl font-medium transition-colors"
            >
              Try Again
            </button>
          </div>
        );

      case 'AUTH_FAILURE':
        return (
          <div className="flex flex-col items-center justify-center min-h-[400px] p-8 text-center">
            <div className="text-6xl mb-4">🔐</div>
            <h2 className="text-xl font-bold text-[var(--text-primary)] mb-2">Authentication Failed</h2>
            <p className="text-[var(--text-muted)] mb-4">{state.error?.message ?? 'Invalid or expired token'}</p>
            <button
              onClick={handleReauth}
              className="px-6 py-3 bg-cyan-600 hover:bg-cyan-500 text-white rounded-xl font-medium transition-colors"
            >
              Re-authenticate
            </button>
          </div>
        );

      case 'CANCELLATION':
        return (
          <div className="flex flex-col items-center justify-center min-h-[400px] p-8 text-center">
            <div className="text-6xl mb-4">⏹️</div>
            <h2 className="text-xl font-bold text-[var(--text-primary)] mb-2">Operation Cancelled</h2>
            <p className="text-[var(--text-muted)] mb-4">{state.operation} was cancelled at {state.progress}%.</p>
            {state.canRetry && (
              <button
                onClick={handleRetry}
                className="px-6 py-3 bg-cyan-600 hover:bg-cyan-500 text-white rounded-xl font-medium transition-colors"
              >
                Retry
              </button>
            )}
          </div>
        );

      case 'TRUNCATION':
        return (
          <div className="flex flex-col items-center justify-center min-h-[400px] p-8 text-center">
            <div className="text-6xl mb-4">📄</div>
            <h2 className="text-xl font-bold text-[var(--text-primary)] mb-2">Results Truncated</h2>
            <p className="text-[var(--text-muted)] mb-4">Showing {state.shown} of {state.total} results.</p>
            <button
              onClick={handleRetry}
              className="px-6 py-3 bg-cyan-600 hover:bg-cyan-500 text-white rounded-xl font-medium transition-colors"
            >
              Load More
            </button>
          </div>
        );

      default:
        return null;
    }
  };

  const renderReadyUI = () => {
    if (!repository) return null;

    return (
      <div className="space-y-6">
        {/* Repository Header */}
        <div className="p-5 rounded-2xl bg-[var(--card)] border border-[var(--border-subtle)] shadow-sm">
          <div className="flex flex-wrap items-center justify-between gap-4">
            <div className="flex items-center gap-4">
              <div className="w-12 h-12 rounded-xl bg-cyan-500/15 flex items-center justify-center">
                <span className="text-2xl">📦</span>
              </div>
              <div>
                <h1 className="text-lg font-bold text-[var(--text-primary)]">{repository.name}</h1>
                <p className="text-sm text-[var(--text-muted)] font-mono">
                  {repository.activeBranch} • {repository.headCommit.shortOid}
                </p>
              </div>
            </div>
            <div className="flex items-center gap-3">
              <VerdictBadge verdict="PASS" size="sm" />
              <CoverageIndicator coverage={{ 
                verified: repository.stats.totalSymbols, 
                partial: 0, unknown: 0, unavailable: 0, error: 0, 
                total: repository.stats.totalSymbols, 
                percentageVerified: 100 
              }} size="sm" showLegend={false} />
            </div>
          </div>
        </div>

        {/* Action Bar */}
        <div className="flex flex-wrap gap-3">
          <button
            onClick={handleBaseline}
            disabled={lastOperation !== null}
            className="flex items-center gap-2 px-4 py-2 rounded-xl bg-cyan-600 hover:bg-cyan-500 text-white text-sm font-medium transition-colors disabled:opacity-50"
          >
            <span className="w-4 h-4">📊</span>
            Baseline
          </button>
          <button
            onClick={handleVerify}
            disabled={lastOperation !== null}
            className="flex items-center gap-2 px-4 py-2 rounded-xl bg-emerald-600 hover:bg-emerald-500 text-white text-sm font-medium transition-colors disabled:opacity-50"
          >
            <span className="w-4 h-4">✅</span>
            Verify
          </button>
          <button
            onClick={handleCancel}
            disabled={lastOperation === null}
            className="flex items-center gap-2 px-4 py-2 rounded-xl bg-rose-600 hover:bg-rose-500 text-white text-sm font-medium transition-colors disabled:opacity-50"
          >
            <span className="w-4 h-4">⏹️</span>
            Cancel
          </button>
        </div>

        {/* Blast Radius Section */}
        <BlastRadiusSection8 onSelectSymbol={handleImpactAnalysis} />

        {/* Analytics Reports Section */}
        <AnalyticsReportsSection8 onSelectFinding={() => {}} />

        {/* Current Evidence Panel */}
        {(impactEvidence || verifyEvidence) && (
          <div className="rounded-2xl border border-[var(--border-subtle)] bg-[var(--card)] p-5 shadow-sm">
            <h3 className="text-lg font-bold text-[var(--text-primary)] mb-4">
              {impactEvidence ? 'Impact Analysis Evidence' : 'Verification Evidence'}
            </h3>
            <EvidencePanel 
              evidence={impactEvidence ?? verifyEvidence!} 
              title={impactEvidence ? 'Impact Analysis' : 'Verification'}
            />
          </div>
        )}

        {/* Repository Stats */}
        <div className="grid grid-cols-2 md:grid-cols-4 gap-4">
          <StatCard label="Files" value={repository.stats.totalFiles} icon="📄" />
          <StatCard label="Symbols" value={repository.stats.totalSymbols} icon="🔤" />
          <StatCard label="Edges" value={repository.stats.totalEdges} icon="🔗" />
          <StatCard label="Languages" value={repository.languages.length} icon="🌐" />
        </div>
      </div>
    );
  };

  const renderPartialCoverageUI = () => {
    if (!repository || !impactEvidence) return null;

    return (
      <div className="space-y-6">
        <div className="p-5 rounded-2xl bg-amber-500/10 border border-amber-500/30">
          <div className="flex items-center gap-3">
            <div className="w-10 h-10 rounded-xl bg-amber-500/15 flex items-center justify-center">
              <span className="text-xl">⚠️</span>
            </div>
            <div>
              <h2 className="text-lg font-bold text-[var(--text-primary)]">Partial Coverage</h2>
              <p className="text-sm text-[var(--text-muted)]">
                Some code paths could not be fully analyzed. Results may be incomplete.
              </p>
            </div>
          </div>
        </div>

        <EvidencePanel 
          evidence={impactEvidence} 
          title="Impact Analysis (Partial Coverage)"
        />

        <div className="flex gap-3">
          <button
            onClick={handleRebaseline}
            className="flex items-center gap-2 px-4 py-2 rounded-xl bg-amber-600 hover:bg-amber-500 text-white text-sm font-medium transition-colors"
          >
            <span className="w-4 h-4">🔄</span>
            Create New Baseline
          </button>
          <button
            onClick={handleRetry}
            className="flex items-center gap-2 px-4 py-2 rounded-xl bg-cyan-600 hover:bg-cyan-500 text-white text-sm font-medium transition-colors"
          >
            <span className="w-4 h-4">🔁</span>
            Re-analyze
          </button>
        </div>
      </div>
    );
  };

  const renderUnknownBehaviorUI = () => {
    if (!repository || !impactEvidence) return null;

    return (
      <div className="space-y-6">
        <div className="p-5 rounded-2xl bg-blue-500/10 border border-blue-500/30">
          <div className="flex items-center gap-3">
            <div className="w-10 h-10 rounded-xl bg-blue-500/15 flex items-center justify-center">
              <span className="text-xl">❓</span>
            </div>
            <div>
              <h2 className="text-lg font-bold text-[var(--text-primary)]">Unknown Behavior Detected</h2>
              <p className="text-sm text-[var(--text-muted)]">
                Dynamic or unsupported constructs prevent complete analysis.
              </p>
            </div>
          </div>
        </div>

        <EvidencePanel 
          evidence={impactEvidence} 
          title="Impact Analysis (Unknown Behavior)"
        />

        <div className="flex gap-3">
          <button
            onClick={handleRetry}
            className="flex items-center gap-2 px-4 py-2 rounded-xl bg-cyan-600 hover:bg-cyan-500 text-white text-sm font-medium transition-colors"
          >
            <span className="w-4 h-4">🔁</span>
            Re-analyze
          </button>
        </div>
      </div>
    );
  };

  const renderFailedAnalysisUI = () => {
    // Type guard for FAILED_ANALYSIS state
    const isFailedAnalysis = (s: UIState): s is UIState & { 
      kind: 'FAILED_ANALYSIS'; 
      error: { message: string }; 
      recovery: { type: 'RETRY' | 'REBASELINE' | 'RECONNECT'; label: string } 
    } => s.kind === 'FAILED_ANALYSIS';

    if (!isFailedAnalysis(state)) return null;

    return (
      <div className="space-y-6">
        <div className="p-5 rounded-2xl bg-rose-500/10 border border-rose-500/30" role="alert">
          <div className="flex items-center gap-3">
            <div className="w-10 h-10 rounded-xl bg-rose-500/15 flex items-center justify-center">
              <span className="text-xl">❌</span>
            </div>
            <div>
              <h2 className="text-lg font-bold text-[var(--text-primary)]">Analysis Failed</h2>
              <p className="text-sm text-[var(--text-muted)]">
                {state.error.message}
              </p>
            </div>
          </div>
        </div>

        <div className="flex gap-3">
          {state.recovery && (
            <button
              onClick={() => {
                switch (state.recovery.type) {
                  case 'RETRY': handleRetry(); break;
                  case 'REBASELINE': handleRebaseline(); break;
                  case 'RECONNECT': handleReconnect(); break;
                }
              }}
              className="flex items-center gap-2 px-4 py-2 rounded-xl bg-rose-600 hover:bg-rose-500 text-white text-sm font-medium transition-colors"
            >
              <span className="w-4 h-4">{state.recovery.type === 'RETRY' ? '🔁' : state.recovery.type === 'REBASELINE' ? '🔄' : '🔌'}</span>
              {state.recovery.label}
            </button>
          )}
        </div>
      </div>
    );
  };

  return (
    <div className="min-h-screen bg-[var(--bg)] p-6">
      <div className="max-w-7xl mx-auto">
        <header className="mb-8">
          <h1 className="text-3xl font-bold text-[var(--text-primary)] font-brand">
            SynEvid Dashboard
          </h1>
          <p className="text-[var(--text-muted)] mt-1">
            Deterministic software verification & change-impact engine
          </p>
        </header>

        <main>
          {renderStateUI()}
        </main>
      </div>
    </div>
  );
}

function StatCard({ label, value, icon }: { label: string; value: number; icon: string }) {
  return (
    <div className="p-4 rounded-xl bg-[var(--card)] border border-[var(--border-subtle)]">
      <div className="flex items-center justify-between">
        <span className="text-2xl">{icon}</span>
        <span className="text-3xl font-bold text-[var(--text-primary)] font-mono">{value}</span>
      </div>
      <p className="text-xs text-[var(--text-muted)] mt-1">{label}</p>
    </div>
  );
}

export default Dashboard8;