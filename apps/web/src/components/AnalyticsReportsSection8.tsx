// Phase 8: Analytics Reports Section (Typed View Model Version)
// Consumes VerifyViewModel and integrates with EvidencePanel

'use client';

import { useState, useCallback } from 'react';
import { Download, FileBarChart, Loader2, RefreshCw } from 'lucide-react';
import { api, AnalyticsReportEnvelope, AnalyticsReportFormat, AnalyticsReportHistoryEntry, AnalyticsReportReceipt } from '@/lib/api';
import { createVerifyViewModel } from '@/viewmodels/factory';
import { EvidencePanel, VerdictBadge, CoverageIndicator } from '@/components/evidence';
import type { VerifyViewModel, VerifyFindingViewModel } from '@/viewmodels/types';

const FORMATS: AnalyticsReportFormat[] = ['json', 'markdown', 'html', 'sarif', 'bundle'];
const REPORT_SECTIONS = [
  'structural_health', 'static_unreferenced', 'runtime_unobserved', 'newly_dead_after_edit',
  'git_velocity', 'git_evolution', 'ai_session_audit', 'coverage_and_unknowns',
  'performance_and_resources', 'errors_and_recovery',
] as const;

function objectValue(value: unknown): Record<string, unknown> | null {
  return value !== null && typeof value === 'object' && !Array.isArray(value)
    ? value as Record<string, unknown>
    : null;
}

function downloadReport(report: AnalyticsReportEnvelope) {
  const blob = new Blob([report.content], { type: report.content_type });
  const url = URL.createObjectURL(blob);
  const link = document.createElement('a');
  link.href = url;
  link.download = report.filename;
  document.body.appendChild(link);
  link.click();
  link.remove();
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

export function AnalyticsReportsSection8({ 
  onSelectFinding 
}: { 
  onSelectFinding: (filePath: string, stableId: string) => void 
}) {
  const [format, setFormat] = useState<AnalyticsReportFormat>('json');
  const [report, setReport] = useState<AnalyticsReportEnvelope | null>(null);
  const [verifyEvidence, setVerifyEvidence] = useState<VerifyViewModel | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [receipt, setReceipt] = useState<AnalyticsReportReceipt | null>(null);
  const [receiptError, setReceiptError] = useState<string | null>(null);
  const [history, setHistory] = useState<AnalyticsReportHistoryEntry[]>([]);
  const [historyLoaded, setHistoryLoaded] = useState(false);
  const [historyLoading, setHistoryLoading] = useState(false);
  const [historyError, setHistoryError] = useState<string | null>(null);

  const load = useCallback(async (nextFormat = format) => {
    setLoading(true);
    setError(null);
    try {
      const next = await api.getAnalyticsReport(nextFormat);
      setReport(next);
      setReceipt(null);
      setReceiptError(null);
      
      // Create typed view model
      const evidence = createVerifyViewModel(next as any);
      setVerifyEvidence(evidence);
    } catch (cause) {
      setReport(null);
      setVerifyEvidence(null);
      setError(cause instanceof Error ? cause.message : 'Analytics report is unavailable');
    } finally {
      setLoading(false);
    }
  }, [format]);

  const openReceipt = useCallback(async (reportId: string) => {
    setReceiptError(null);
    try {
      setReceipt(await api.getAnalyticsReportReceipt(reportId));
    } catch (cause) {
      setReceipt(null);
      setReceiptError(cause instanceof Error ? cause.message : 'Persisted evidence receipt is unavailable');
    }
  }, []);

  const loadHistory = useCallback(async () => {
    setHistoryLoading(true);
    setHistoryError(null);
    try {
      setHistory(await api.getAnalyticsReportHistory());
      setHistoryLoaded(true);
    } catch (cause) {
      setHistory([]);
      setHistoryLoaded(true);
      setHistoryError(cause instanceof Error ? cause.message : 'Report history is unavailable');
    } finally {
      setHistoryLoading(false);
    }
  }, []);

  const reportData = objectValue(report?.report);

  return (
    <section className="rounded-2xl border border-[var(--border-subtle)] bg-[var(--card)] p-5 shadow-sm" aria-label="Analytics reports">
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div>
          <div className="flex items-center gap-2 text-sm font-bold text-[var(--text-primary)] font-brand">
            <FileBarChart className="h-4 w-4 text-cyan-400" />
            Analytics & Reports
          </div>
          <p className="mt-1 text-xs text-[var(--text-muted)] font-mono">
            Evidence-scoped structural, static-reference, Git, and session reports. Unsupported data is labeled unavailable.
          </p>
        </div>
        <div className="flex items-center gap-2">
          <button onClick={() => void load()} disabled={loading} className="rounded-lg border border-[var(--border-subtle)] p-2 text-[var(--text-muted)] hover:text-[var(--text-primary)] disabled:opacity-50" title="Refresh analytics">
            {loading ? <Loader2 className="h-3.5 w-3.5 animate-spin" /> : <RefreshCw className="h-3.5 w-3.5" />}
          </button>
          <button onClick={() => report && downloadReport(report)} disabled={!report} className="flex items-center gap-1.5 rounded-lg border border-cyan-500/30 px-2.5 py-1.5 text-[11px] font-mono text-cyan-300 hover:bg-cyan-500/10 disabled:opacity-40">
            <Download className="h-3.5 w-3.5" /> Export
          </button>
        </div>
      </div>
      <div className="mt-4 flex flex-wrap gap-2">
        {FORMATS.map((candidate) => (
          <button
            key={candidate}
            onClick={() => { setFormat(candidate); void load(candidate); }}
            className={`rounded-lg px-3 py-1.5 text-[11px] font-mono uppercase transition-colors ${format === candidate ? 'bg-cyan-500/15 text-cyan-300 border border-cyan-500/40' : 'border border-[var(--border-subtle)] text-[var(--text-muted)] hover:text-[var(--text-primary)]'}`}
          >
            {candidate}
          </button>
        ))}
      </div>
      {error && <div className="mt-3 rounded-lg border border-rose-500/30 bg-rose-500/5 p-3 text-xs font-mono text-rose-300">{error}</div>}
      
      {report && (
        <div className="mt-4 space-y-2">
          <div className="flex flex-wrap items-center justify-between gap-2 text-[10px] font-mono text-[var(--text-muted)]">
            <span>{report.filename}</span>
            <span title={report.digest}>{report.digest.slice(0, 24)}…</span>
            <VerdictBadge verdict={verifyEvidence?.verdict ?? 'UNKNOWN'} size="sm" />
            <CoverageIndicator 
              coverage={{ 
                verified: verifyEvidence?.summary?.passed ?? 0,
                partial: verifyEvidence?.summary?.partial ?? 0,
                unknown: verifyEvidence?.summary?.unknown ?? 0,
                unavailable: 0,
                error: verifyEvidence?.summary?.failed ?? 0,
                total: verifyEvidence?.summary?.totalRules ?? 0,
                percentageVerified: verifyEvidence?.summary?.percentageVerified ?? 0,
              }} 
              size="sm" 
              showLegend={false} 
            />
          </div>
          {reportData && (
            <>
              <p className="text-[10px] font-mono text-[var(--text-muted)]">
                Scope: snapshot {String(objectValue(reportData.scope)?.snapshot_id ?? 'unavailable')} · report {String(reportData.report_id ?? report.digest)}
              </p>
              <div className="grid gap-2 sm:grid-cols-2 xl:grid-cols-3">
                {REPORT_SECTIONS.map((key) => {
                  const section = objectValue(reportData[key]);
                  if (!section) return null;
                  return (
                    <div key={key} className="rounded-lg border border-[var(--border-subtle)] p-2">
                      <div className="text-[10px] font-mono text-[var(--text-muted)]">{key.replaceAll('_', ' ')}</div>
                      <div className="mt-1 text-xs font-semibold text-[var(--text-primary)]">{String(section.status ?? 'UNAVAILABLE')}</div>
                      {typeof section.reason === 'string' && <p className="mt-1 text-[10px] text-[var(--text-muted)]">{section.reason}</p>}
                      <dl className="mt-2 space-y-1 border-t border-[var(--border-subtle)] pt-2 text-[9px] font-mono text-[var(--text-muted)]">
                        <div><dt className="inline">Evidence basis: </dt><dd className="inline break-words">{String(section.evidence_basis ?? section.evidence_kind ?? 'Not emitted by this report section')}</dd></div>
                        <div><dt className="inline">Coverage: </dt><dd className="inline">{String(section.coverage_state ?? 'Not emitted')}</dd></div>
                        <div><dt className="inline">Evidence digest: </dt><dd className="inline break-all">{String(section.evidence_digest ?? section.result_digest ?? section.graph_edge_digest ?? 'Not emitted')}</dd></div>
                      </dl>
                      {typeof reportData.report_id === 'string' && (
                        <a href="#analytics-evidence-receipt" className="mt-2 inline-block text-[9px] font-mono text-cyan-300 underline underline-offset-2">
                          Report receipt: {reportData.report_id.slice(0, 18)}…
                        </a>
                      )}
                    </div>
                  );
                })}
              </div>
            </>
          )}
        </div>
      )}

      {/* Full Evidence Panel */}
      {verifyEvidence && (
        <div className="mt-6">
          <EvidencePanel 
            evidence={verifyEvidence} 
            title="Verification Evidence"
          />
        </div>
      )}

      <div className="mt-4 flex flex-wrap gap-2">
        <button 
          onClick={loadHistory} 
          disabled={historyLoading} 
          className="rounded-lg border border-[var(--border-subtle)] px-3 py-1.5 text-[11px] font-mono text-[var(--text-muted)] hover:text-[var(--text-primary)] disabled:opacity-50"
        >
          {historyLoading ? 'Loading…' : historyLoaded ? 'Refresh History' : 'Load History'}
        </button>
        {historyLoaded && history.length === 0 && !historyLoading && <span className="self-center text-[11px] text-[var(--text-muted)]">No previous reports</span>}
      </div>
      {historyError && <div className="mt-2 rounded-lg border border-rose-500/30 bg-rose-500/5 p-2 text-[10px] font-mono text-rose-300">{historyError}</div>}
      {historyLoaded && history.length > 0 && (
        <div className="mt-3 space-y-2 max-h-60 overflow-auto">
          {history.map((entry) => (
            <div key={entry.report_id} className="p-2 rounded-lg border border-[var(--border-subtle)] bg-[var(--card-elevated)]">
              <div className="flex items-center justify-between gap-2 text-[10px] font-mono">
                <span className="text-[var(--text-primary)]">{entry.report_id.slice(0, 16)}…</span>
                <span className="text-[var(--text-muted)]">{entry.format.toUpperCase()}</span>
                <span className="text-[var(--text-muted)]">{new Date(entry.created_at).toLocaleString()}</span>
                <button 
                  onClick={() => openReceipt(entry.report_id)} 
                  className="text-cyan-300 hover:text-cyan-200 underline underline-offset-1"
                >
                  Receipt
                </button>
              </div>
              {receipt && receipt.report_id === entry.report_id && (
                <div className="mt-2 text-[9px] font-mono text-[var(--text-muted)] break-all">
                  Digest: {receipt.evidence_digest}
                </div>
              )}
            </div>
          ))}
        </div>
      )}
    </section>
  );
}

export default AnalyticsReportsSection8;