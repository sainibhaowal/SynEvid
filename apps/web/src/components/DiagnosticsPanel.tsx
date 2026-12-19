'use client';

import React from 'react';
import {
  buildDiagnosticsViewModel,
  DiagnosticsBundlePayload,
  DiagnosticsHealthPayload,
} from '@/viewmodels/diagnostics';

export interface DiagnosticsPanelProps {
  daemonReachable: boolean;
  errorMessage?: string | null;
  health?: DiagnosticsHealthPayload | null;
  bundle?: DiagnosticsBundlePayload | null;
}

/**
 * Phase 11 (P11-09) — Read-only diagnostics panel rendered strictly from live
 * daemon health/bundle payloads. Absent values show "not measured" / "unavailable".
 */
export default function DiagnosticsPanel({
  daemonReachable,
  errorMessage,
  health,
  bundle,
}: DiagnosticsPanelProps) {
  const vm = buildDiagnosticsViewModel({
    daemonReachable,
    errorMessage,
    health,
    bundle,
  });

  return (
    <section
      aria-label="Diagnostics"
      data-diagnostics-state={vm.state}
      className="rounded-2xl border border-[var(--border-subtle)] bg-[var(--card)] p-4 space-y-3 text-xs font-mono"
    >
      <header className="flex items-center justify-between">
        <h3 className="font-bold text-[var(--text-primary)]">Diagnostics</h3>
        <span className="px-2 py-0.5 rounded bg-[var(--card-elevated)] text-[var(--text-muted)] uppercase">
          {vm.statusLabel}
        </span>
      </header>

      <dl className="grid grid-cols-2 gap-2 text-[var(--text-secondary)]">
        <div>
          <dt className="text-[var(--text-muted)]">Version</dt>
          <dd>{vm.versionLabel}</dd>
        </div>
        <div>
          <dt className="text-[var(--text-muted)]">Uptime</dt>
          <dd>{vm.uptimeLabel}</dd>
        </div>
        <div>
          <dt className="text-[var(--text-muted)]">Queue depth</dt>
          <dd>{vm.queueDepthLabel}</dd>
        </div>
        <div>
          <dt className="text-[var(--text-muted)]">Last event seq</dt>
          <dd>{vm.lastEventSeqLabel}</dd>
        </div>
        <div className="col-span-2">
          <dt className="text-[var(--text-muted)]">Bundle digest</dt>
          <dd className="truncate">{vm.digestLabel}</dd>
        </div>
      </dl>

      {vm.recoveryAction && (
        <p className="rounded-lg bg-amber-500/10 border border-amber-500/30 p-2 text-amber-300">
          {vm.recoveryAction}
        </p>
      )}

      {vm.state === 'ready' ? (
        <ul className="space-y-1 max-h-48 overflow-y-auto">
          {vm.logTail.map((entry, idx) => (
            <li
              key={`${entry.request_id}-${idx}`}
              className="flex gap-2 rounded px-2 py-1 bg-[var(--card-elevated)]"
            >
              <span className="uppercase text-[var(--text-muted)]">{entry.severity}</span>
              <span className="truncate">{entry.request_id}</span>
              <span className="truncate flex-1">{entry.message}</span>
            </li>
          ))}
        </ul>
      ) : (
        <p className="text-[var(--text-muted)]">
          {vm.state === 'no-daemon' ? 'Daemon unavailable.' : 'No diagnostics log entries recorded.'}
        </p>
      )}
    </section>
  );
}
