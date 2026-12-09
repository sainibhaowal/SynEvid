// Phase 8: Evidence Panel Component
// Displays scope, coverage, provenance, and recovery action for any verdict
// Consumes typed view models ONLY - no calculation logic

'use client';

import React from 'react';
import type { EvidenceViewModel, RecoveryAction, CoverageSummary, AnalysisGap, ProvenanceViewModel, AffectedElementsViewModel, BaselineIdentity, SessionIdentity, EvidenceReceiptViewModel } from '../../viewmodels/types';
import { VerdictBadge } from './VerdictBadge';
import { CoverageIndicator } from './CoverageIndicator';
import { RecoveryActions } from './RecoveryActions';

interface EvidencePanelProps {
  evidence: EvidenceViewModel;
  title?: string;
  compact?: boolean;
  onRecoveryAction?: (action: RecoveryAction) => void;
}

export function EvidencePanel({
  evidence,
  title = 'Analysis Evidence',
  compact = false,
  onRecoveryAction,
}: EvidencePanelProps) {
  if (!evidence) return null;

  return (
    <section className="evidence-panel" data-testid="evidence-panel" role="region" aria-label={title}>
      <header className="evidence-header">
        <h2 className="evidence-title">{title}</h2>
        <VerdictBadge verdict={evidence.provenance.source === 'DAEMON' ? 'PASS' : 'UNKNOWN'} />
      </header>

      {!compact && (
        <>
          <ScopeSection scope={evidence.scope} />
          <CoverageSection coverage={evidence.gaps.length > 0 ? { verified: 0, partial: 1, unknown: 0, unavailable: 0, error: 0, total: 1, percentageVerified: 0 } : { verified: 1, partial: 0, unknown: 0, unavailable: 0, error: 0, total: 1, percentageVerified: 100 }} />
          <GapsSection gaps={evidence.gaps} />
          <ProvenanceSection provenance={evidence.provenance} />
        </>
      )}

      <AffectedSection affected={evidence.affected} compact={compact} />
      <IdentitySection baseline={evidence.baseline} session={evidence.session} />
      <ReceiptSection receipt={evidence.receipt} />
      <RecoveryActions actions={evidence.recovery ? [evidence.recovery] : []} onAction={onRecoveryAction} />
    </section>
  );
}

// ============================================================================
// SUB-COMPONENTS
// ============================================================================

function ScopeSection({ scope }: { scope: EvidenceViewModel['scope'] }) {
  return (
    <details className="evidence-section scope-section">
      <summary>Scope</summary>
      <dl className="evidence-dl">
        <dt>Operation</dt>
        <dd>{scope.operation}</dd>
        <dt>Seed Symbols</dt>
        <dd>{scope.seedSymbols.length > 0 ? scope.seedSymbols.join(', ') : '—'}</dd>
        <dt>Max Depth</dt>
        <dd>{scope.maxDepth?.toString() ?? 'unlimited'}</dd>
        <dt>Budget</dt>
        <dd>{scope.budget?.toString() ?? 'unlimited'}</dd>
        <dt>Edge Kinds</dt>
        <dd>{scope.edgeKinds.length > 0 ? scope.edgeKinds.join(', ') : 'all'}</dd>
        <dt>Timestamp</dt>
        <dd>{new Date(scope.timestamp).toLocaleString()}</dd>
      </dl>
    </details>
  );
}

function CoverageSection({ coverage }: { coverage: CoverageSummary }) {
  const percentage = coverage.total > 0 ? coverage.percentageVerified : 100;

  return (
    <details className="evidence-section coverage-section">
      <summary>Coverage: {percentage}% Verified</summary>
      <CoverageIndicator coverage={coverage} />
      <dl className="evidence-dl">
        <dt>Verified</dt>
        <dd>{coverage.verified}</dd>
        <dt>Partial</dt>
        <dd>{coverage.partial}</dd>
        <dt>Unknown</dt>
        <dd>{coverage.unknown}</dd>
        <dt>Unavailable</dt>
        <dd>{coverage.unavailable}</dd>
        <dt>Error</dt>
        <dd>{coverage.error}</dd>
        <dt>Total</dt>
        <dd>{coverage.total}</dd>
      </dl>
    </details>
  );
}

function GapsSection({ gaps }: { gaps: AnalysisGap[] }) {
  if (gaps.length === 0) return null;

  return (
    <details className="evidence-section gaps-section">
      <summary>Gaps ({gaps.length})</summary>
      <ul className="gaps-list" role="list">
        {gaps.map((gap, i) => (
          <li key={i} className={`gap-item gap-${gap.severity.toLowerCase()}`}>
            <span className="gap-kind">{gap.kind}</span>
            <span className="gap-desc">{gap.description}</span>
            {gap.affectedSymbols.length > 0 && (
              <span className="gap-symbols">{gap.affectedSymbols.length} symbols</span>
            )}
            {gap.files.length > 0 && (
              <span className="gap-files">{gap.files.length} files</span>
            )}
          </li>
        ))}
      </ul>
    </details>
  );
}

function ProvenanceSection({ provenance }: { provenance: ProvenanceViewModel }) {
  return (
    <details className="evidence-section provenance-section">
      <summary>Provenance</summary>
      <dl className="evidence-dl">
        <dt>Source</dt>
        <dd>{provenance.source}</dd>
        <dt>Daemon Version</dt>
        <dd>{provenance.daemonVersion}</dd>
        <dt>Duration</dt>
        <dd>{provenance.analysisDurationMs}ms</dd>
        <dt>Cache Hit</dt>
        <dd>{provenance.cacheHit ? 'Yes' : 'No'}</dd>
        {provenance.warnings.length > 0 && (
          <>
            <dt>Warnings</dt>
            <dd>
              <ul>{provenance.warnings.map((w, i) => <li key={i}>{w}</li>)}</ul>
            </dd>
          </>
        )}
      </dl>
    </details>
  );
}

function AffectedSection({ affected, compact }: { affected: AffectedElementsViewModel; compact: boolean }) {
  if (affected.totalAffected === 0 && compact) return null;

  return (
    <details className="evidence-section affected-section" open={!compact}>
      <summary>Affected Elements ({affected.totalAffected})</summary>
      {affected.damagedCallers.length > 0 && (
        <div className="affected-group">
          <h4>Damaged Callers ({affected.damagedCallers.length})</h4>
          <ul className="affected-list" role="list">
            {affected.damagedCallers.slice(0, compact ? 5 : undefined).map((caller, i) => (
              <li key={i} className={`affected-item severity-${caller.severity.toLowerCase()}`}>
                <code>{caller.qualifiedName}</code>
                <span className="location">{caller.filePath}:{caller.line}:{caller.column}</span>
                <span className="diagnostic">{caller.diagnostic}</span>
                {caller.callPath.length > 0 && (
                  <details>
                    <summary>Call Path</summary>
                    <ol>{caller.callPath.map((p, i) => <li key={i}>{p}</li>)}</ol>
                  </details>
                )}
              </li>
            ))}
            {compact && affected.damagedCallers.length > 5 && (
              <li className="affected-more">+{affected.damagedCallers.length - 5} more</li>
            )}
          </ul>
        </div>
      )}

      {affected.newlyDeadSymbols.length > 0 && (
        <div className="affected-group">
          <h4>Dead Symbols ({affected.newlyDeadSymbols.length})</h4>
          <ul className="affected-list" role="list">
            {affected.newlyDeadSymbols.slice(0, compact ? 5 : undefined).map((sym, i) => (
              <li key={i} className="affected-item">
                <code>{sym.qualifiedName}</code>
                <span className="kind">{sym.kind}</span>
                <span className="reason">{sym.reason}</span>
              </li>
            ))}
          </ul>
        </div>
      )}

      {affected.brokenImports.length > 0 && (
        <div className="affected-group">
          <h4>Broken Imports ({affected.brokenImports.length})</h4>
          <ul className="affected-list" role="list">
            {affected.brokenImports.slice(0, compact ? 5 : undefined).map((imp, i) => (
              <li key={i} className="affected-item">
                <span className="file">{imp.filePath}:{imp.line}</span>
                <code>{imp.importPath}</code>
                <span className="reason">{imp.reason}</span>
              </li>
            ))}
          </ul>
        </div>
      )}

      {affected.syntaxErrors.length > 0 && (
        <div className="affected-group">
          <h4>Syntax Errors ({affected.syntaxErrors.length})</h4>
          <ul className="affected-list" role="list">
            {affected.syntaxErrors.slice(0, compact ? 5 : undefined).map((err, i) => (
              <li key={i} className="affected-item severity-high">
                <span className="file">{err.filePath}:{err.line}:{err.column}</span>
                <span className="message">{err.message}</span>
              </li>
            ))}
          </ul>
        </div>
      )}
    </details>
  );
}

function IdentitySection({
  baseline,
  session,
}: {
  baseline: BaselineIdentity;
  session: SessionIdentity | null;
}) {
  return (
    <details className="evidence-section identity-section">
      <summary>Identity</summary>
      <dl className="evidence-dl">
        <dt>Snapshot ID</dt>
        <dd><code>{baseline.snapshotId}</code></dd>
        <dt>Commit</dt>
        <dd><code>{baseline.commitShort}</code> ({baseline.branch})</dd>
        <dt>Timestamp</dt>
        <dd>{new Date(baseline.timestamp).toLocaleString()}</dd>
        <dt>BLAKE3 Digest</dt>
        <dd><code>{baseline.blake3Digest}</code></dd>
        {session && (
          <>
            <dt>Session</dt>
            <dd><code>{session.sessionId}</code></dd>
            <dt>Workflow</dt>
            <dd>{session.workflowId ?? '—'}</dd>
            <dt>Event Seq</dt>
            <dd>{session.eventSeq}</dd>
            <dt>Actor</dt>
            <dd>{session.actor}</dd>
          </>
        )}
      </dl>
    </details>
  );
}

function ReceiptSection({ receipt }: { receipt: EvidenceReceiptViewModel }) {
  return (
    <details className="evidence-section receipt-section">
      <summary>Receipt & Verification</summary>
      <dl className="evidence-dl">
        <dt>Operation ID</dt>
        <dd><code>{receipt.operationId}</code></dd>
        <dt>BLAKE3 Digest</dt>
        <dd><code>{receipt.digest}</code></dd>
        <dt>Timestamp</dt>
        <dd>{new Date(receipt.timestamp).toLocaleString()}</dd>
        <dt>Verified</dt>
        <dd>{receipt.verified ? '✓ Valid' : '✗ Invalid'}</dd>
      </dl>
    </details>
  );
}