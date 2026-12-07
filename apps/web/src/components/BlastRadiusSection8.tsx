// Phase 8: Blast Radius Section (Typed View Model Version)
// Consumes ImpactViewModel instead of raw API responses
// Integrates with EvidencePanel for full evidence presentation

'use client';

import React, { useState, useCallback } from 'react';
import { Search, Radio, Layers, AlertTriangle } from 'lucide-react';
import { api, EgoNetwork } from '@/lib/api';
import { createImpactViewModel } from '@/viewmodels/factory';
import { EvidencePanel, VerdictBadge, CoverageIndicator } from '@/components/evidence';
import type { ImpactViewModel } from '@/viewmodels/types';

interface BlastRadiusSection8Props {
  onSelectSymbol?: (symbolId: string) => void;
  onEvidenceUpdate?: (evidence: ImpactViewModel) => void;
  initialSymbol?: string;
}

export function BlastRadiusSection8({ 
  onSelectSymbol, 
  onEvidenceUpdate,
  initialSymbol 
}: BlastRadiusSection8Props) {
  const [seedInput, setSeedInput] = useState(initialSymbol ?? '');
  const [evidence, setEvidence] = useState<ImpactViewModel | null>(null);
  const [isLoading, setIsLoading] = useState(false);
  const [queryError, setQueryError] = useState<string | null>(null);
  const requestSequence = useRef(0);

  const handleAnalyze = useCallback(async (e: React.FormEvent) => {
    e.preventDefault();
    const stableId = seedInput.trim();
    if (!stableId) return;
    const sequence = ++requestSequence.current;
    setIsLoading(true);
    setQueryError(null);
    
    try {
      const result = await api.getEgoNetwork(stableId);
      if (sequence === requestSequence.current) {
        const impactEvidence = createImpactViewModel(result as any, {
          seedSymbols: [stableId],
          maxDepth: 3,
          budget: 1000,
          edgeKinds: ['calls', 'imports'],
        });
        setEvidence(impactEvidence);
        onEvidenceUpdate?.(impactEvidence);
      }
    } catch (error) {
      if (sequence === requestSequence.current) {
        setEvidence(null);
        setQueryError(error instanceof Error ? error.message : 'Unable to query the active repository graph');
      }
    } finally {
      if (sequence === requestSequence.current) setIsLoading(false);
    }
  }, [seedInput, onEvidenceUpdate]);

  const callers = evidence?.blastRadius?.damagedCallers ?? [];
  const callees = evidence?.blastRadius?.callees ?? []; // Would need to add to BlastRadiusViewModel
  const coverage = evidence?.coverage ?? 'UNKNOWN';
  const verdict = evidence?.verdict ?? 'UNKNOWN';

  return (
    <div className="space-y-6">
      <div className="p-5 rounded-2xl bg-[var(--card)] border border-[var(--border-subtle)] shadow-sm">
        <div className="flex items-center justify-between mb-4">
          <div className="flex items-center gap-2 text-xs uppercase font-mono tracking-wider text-[var(--text-muted)] font-semibold">
            <span>Persisted Dependency Explorer (FR-008)</span>
          </div>
          <div className="flex items-center gap-2">
            <VerdictBadge verdict={verdict} size="sm" />
            <CoverageIndicator 
              coverage={{ 
                verified: evidence?.blastRadius?.verified ?? 0,
                partial: evidence?.blastRadius?.partial ?? 0,
                unknown: evidence?.blastRadius?.unknown ?? 0,
                unavailable: evidence?.blastRadius?.unavailable ?? 0,
                error: evidence?.blastRadius?.error ?? 0,
                total: evidence?.blastRadius?.totalSymbols ?? 0,
                percentageVerified: evidence?.blastRadius?.percentageVerified ?? 0,
              }} 
              size="sm" 
              showLegend={false} 
            />
          </div>
        </div>
        
        <h2 className="text-base font-bold text-[var(--text-primary)] mb-4">
          Direct Callers & Callees
        </h2>

        <form onSubmit={handleAnalyze} className="flex gap-2 mb-4">
          <div className="relative flex-1">
            <Search className="w-4 h-4 absolute left-3.5 top-1/2 -translate-y-1/2 text-[var(--text-muted)]" />
            <input
              type="text"
              value={seedInput}
              onChange={(e) => setSeedInput(e.target.value)}
              placeholder="Enter a stable symbol ID from the active repository..."
              className="w-full pl-10 pr-4 py-2 text-xs font-mono rounded-xl bg-[var(--card-elevated)] border border-[var(--border-subtle)] text-[var(--text-primary)] focus:outline-none focus:border-cyan-500"
            />
          </div>
          <button
            type="submit"
            className="px-5 py-2 text-xs font-semibold rounded-xl bg-cyan-600 hover:bg-cyan-500 text-white transition-colors shrink-0"
            disabled={isLoading || !seedInput.trim()}
          >
            {isLoading ? 'Querying…' : 'Inspect Dependencies'}
          </button>
        </form>

        <p className="mb-3 text-[11px] font-mono text-[var(--text-muted)]">
          Results come from the active repository's persisted graph. Coverage: <strong>{coverage}</strong>.
        </p>

        {queryError && (
          <div role="alert" className="mb-3 p-3 rounded-lg border border-rose-500/30 bg-rose-500/5 text-xs font-mono text-rose-300">
            {queryError}
          </div>
        )}

        {evidence && !evidence.blastRadius?.targetNode && (
          <p role="status" className="mb-3 text-xs text-[var(--text-muted)]">No persisted symbol matches that ID.</p>
        )}
      </div>

      {evidence && (
        <EvidencePanel 
          evidence={evidence} 
          title="Blast Radius Analysis"
        />
      )}

      <div className="grid grid-cols-1 md:grid-cols-2 gap-6">
        <div className="p-5 rounded-2xl bg-[var(--card)] border border-[var(--border-subtle)] shadow-sm">
          <div className="flex items-center justify-between mb-4">
            <div className="flex items-center space-x-2 font-semibold text-sm text-emerald-600 dark:text-emerald-400">
              <Radio className="w-4 h-4" />
              <span>Damaged Callers</span>
            </div>
            <span className="text-xs font-mono px-2 py-0.5 rounded-xl bg-emerald-500/15 text-emerald-600 dark:text-emerald-400 font-bold">
              {callers.length} Callers
            </span>
          </div>

          <div className="space-y-2 font-mono text-xs">
            {callers.map((caller) => (
              <button
                type="button"
                key={caller.stableId}
                onClick={() => onSelectSymbol?.(caller.qualifiedName)}
                className="w-full text-left p-3 rounded-xl bg-[var(--card-elevated)] border border-[var(--border-subtle)] hover:border-emerald-500/40 transition-colors"
                aria-label={`Focus caller ${caller.qualifiedName}`}
              >
                <span className="block text-[var(--text-primary)] font-medium break-all">{caller.qualifiedName}</span>
                <span className="block mt-1 text-[var(--text-muted)]">{caller.filePath}:{caller.line}:{caller.column}</span>
                {caller.diagnostic && (
                  <span className="block mt-1 text-rose-500 dark:text-rose-400">{caller.diagnostic}</span>
                )}
              </button>
            ))}
            {evidence?.blastRadius?.targetNode && callers.length === 0 && (
              <p className="text-[var(--text-muted)]">No damaged callers found.</p>
            )}
            {!evidence && !queryError && (
              <p className="text-[var(--text-muted)]">Search a symbol to inspect its actual callers.</p>
            )}
          </div>
        </div>

        <div className="p-5 rounded-2xl bg-[var(--card)] border border-[var(--border-subtle)] shadow-sm">
          <div className="flex items-center justify-between mb-4">
            <div className="flex items-center space-x-2 font-semibold text-sm text-amber-600 dark:text-amber-400">
              <Layers className="w-4 h-4" />
              <span>Direct Callees</span>
            </div>
            <span className="text-xs font-mono px-2 py-0.5 rounded-xl bg-amber-500/15 text-amber-600 dark:text-amber-400 font-bold">
              {callees.length} Callees
            </span>
          </div>

          <div className="space-y-2 font-mono text-xs">
            {callees.map((callee) => (
              <button
                type="button"
                key={callee.stableId}
                onClick={() => onSelectSymbol?.(callee.qualifiedName)}
                className="w-full text-left p-3 rounded-xl bg-[var(--card-elevated)] border border-[var(--border-subtle)] hover:border-amber-500/40 transition-colors"
                aria-label={`Focus callee ${callee.qualifiedName}`}
              >
                <span className="block text-[var(--text-primary)] font-medium break-all">{callee.qualifiedName}</span>
                <span className="block mt-1 text-[var(--text-muted)]">{callee.filePath}:{callee.line}:{callee.column}</span>
              </button>
            ))}
            {evidence?.blastRadius?.targetNode && callees.length === 0 && (
              <p className="text-[var(--text-muted)]">No callees found.</p>
            )}
            {!evidence && !queryError && (
              <p className="text-[var(--text-muted)]">Search a symbol to inspect its actual callees.</p>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}

// Need useRef for requestSequence
import { useRef } from 'react';

export default BlastRadiusSection8;