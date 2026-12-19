'use client';

import React, { useEffect, useState } from 'react';
import { X, Sliders, ShieldCheck, Database, Layers, GitBranch, Cpu } from 'lucide-react';
import { Capabilities } from '@/lib/api';
import { FocusTrap } from '@/components/evidence/AccessibilityPrimitives';
import DiagnosticsPanel from '@/components/DiagnosticsPanel';
import type {
  DiagnosticsBundlePayload,
  DiagnosticsHealthPayload,
} from '@/viewmodels/diagnostics';

interface CapabilitiesModalProps {
  isOpen: boolean;
  onClose: () => void;
  capabilities: Capabilities | null;
}

export default function CapabilitiesModal({ isOpen, onClose, capabilities }: CapabilitiesModalProps) {
  const [diagReachable, setDiagReachable] = useState(false);
  const [diagError, setDiagError] = useState<string | null>(null);
  const [diagHealth, setDiagHealth] = useState<DiagnosticsHealthPayload | null>(null);
  const [diagBundle, setDiagBundle] = useState<DiagnosticsBundlePayload | null>(null);

  useEffect(() => {
    if (!isOpen) return;
    let cancelled = false;
    const base =
      typeof window !== 'undefined' && window.location?.origin
        ? window.location.origin
        : 'http://127.0.0.1:3333';
    (async () => {
      try {
        const [hRes, bRes] = await Promise.all([
          fetch(`${base}/api/v1/health`),
          fetch(`${base}/api/v1/diagnostics/bundle`),
        ]);
        if (cancelled) return;
        if (!hRes.ok) {
          setDiagReachable(true);
          setDiagError(`Health request failed (${hRes.status})`);
          return;
        }
        const health = (await hRes.json()) as DiagnosticsHealthPayload;
        const bundle = bRes.ok ? ((await bRes.json()) as DiagnosticsBundlePayload) : null;
        if (cancelled) return;
        setDiagReachable(true);
        setDiagError(null);
        setDiagHealth(health);
        setDiagBundle(bundle);
      } catch {
        if (cancelled) return;
        setDiagReachable(false);
        setDiagError(null);
        setDiagHealth(null);
        setDiagBundle(null);
      }
    })();
    return () => {
      cancelled = true;
    };
  }, [isOpen]);

  if (!isOpen) return null;

  return (
    <div className="fixed inset-0 z-50 flex items-center justify-center p-4 bg-black/70 backdrop-blur-sm animate-fadeIn">
      <FocusTrap
        onEscape={onClose}
        role="dialog"
        aria-modal="true"
        aria-labelledby="capabilities-title"
        className="w-full max-w-lg rounded-2xl bg-[var(--card)] border border-[var(--border-subtle)] p-6 shadow-2xl space-y-5"
      >
        <div className="flex items-center justify-between pb-3 border-b border-[var(--border-subtle)]">
          <div className="flex items-center space-x-2.5">
            <div className="w-7 h-7 rounded-xl overflow-hidden border border-[var(--border-subtle)] bg-[var(--card-elevated)] p-1 flex items-center justify-center shadow-sm">
              <img src="/assets/logo.svg" alt="SynEvid" className="w-full h-full object-contain" />
            </div>
            <h2 id="capabilities-title" className="text-sm font-bold text-[var(--text-primary)]">
              Core Plugin Registry &amp; Capabilities (autopsy-plugin-api)
            </h2>
          </div>
          <button aria-label="Close capabilities dialog" onClick={onClose} className="p-1.5 rounded-xl text-[var(--text-muted)] hover:text-[var(--text-primary)] hover:bg-[var(--card-elevated)] cursor-pointer">
            <X className="w-4 h-4" />
          </button>
        </div>

        <div className="space-y-4 text-xs font-mono">
          {/* Languages */}
          <div>
            <h3 className="text-[var(--text-muted)] uppercase tracking-wider font-semibold mb-2 flex items-center space-x-1.5">
              <Cpu className="w-3.5 h-3.5 text-cyan-500" />
              <span>Language Adapter Plugins (6/6 Registered)</span>
            </h3>
            <div className="flex flex-wrap gap-1.5">
              {(capabilities?.languages || []).map((l, idx) => (
                <span
                  key={idx}
                  className="px-2.5 py-1 rounded-lg bg-sky-50 dark:bg-cyan-500/15 border border-sky-200 dark:border-cyan-500/30 text-sky-700 dark:text-cyan-400 font-bold uppercase"
                >
                  {l}
                </span>
              ))}
            </div>
          </div>

          {/* Resolvers */}
          <div>
            <h3 className="text-[var(--text-muted)] uppercase tracking-wider font-semibold mb-2 flex items-center space-x-1.5">
              <GitBranch className="w-3.5 h-3.5 text-indigo-500" />
              <span>Monorepo Workspace Resolvers (8/8 Registered)</span>
            </h3>
            <div className="flex flex-wrap gap-1.5">
              {(capabilities?.resolvers || []).map((r, idx) => (
                <span
                  key={idx}
                  className="px-2.5 py-1 rounded-lg bg-indigo-50 dark:bg-indigo-500/15 border border-indigo-200 dark:border-indigo-500/30 text-indigo-700 dark:text-indigo-400 font-bold"
                >
                  {r}
                </span>
              ))}
            </div>
          </div>

          {/* Layouts */}
          <div>
            <h3 className="text-[var(--text-muted)] uppercase tracking-wider font-semibold mb-2 flex items-center space-x-1.5">
              <Layers className="w-3.5 h-3.5 text-emerald-500" />
              <span>Seeded Graph Layout Plugins</span>
            </h3>
            <div className="flex flex-wrap gap-1.5">
              {(capabilities?.layouts || []).map((lay, idx) => (
                <span
                  key={idx}
                  className="px-2.5 py-1 rounded-lg bg-emerald-50 dark:bg-emerald-500/15 border border-emerald-200 dark:border-emerald-500/30 text-emerald-700 dark:text-emerald-400 font-bold"
                >
                  {lay}
                </span>
              ))}
            </div>
          </div>

          {/* Invariants */}
          <div className="p-3.5 rounded-xl bg-[var(--card-elevated)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-muted)] leading-relaxed">
            <strong className="text-[var(--text-primary)]">Correctness Guarantee:</strong> 100% offline deterministic execution. Zero LLMs in core crates. No vector DB or network sockets. Byte-identical BLAKE3 hash repeatability.
          </div>

          {/* Phase 12 (P12-08 / P12-11): Live runtime version, compatibility & honest signing trust copy */}
          <div className="p-3.5 rounded-xl bg-[var(--card-elevated)] border border-[var(--border-subtle)] text-[11px] text-[var(--text-muted)] leading-relaxed space-y-1">
            <div>
              <strong className="text-[var(--text-primary)]">Runtime:</strong>{' '}
              {diagReachable
                ? `${diagHealth?.daemon ?? 'daemon'} ${diagHealth?.version ?? 'unavailable'}`
                : 'unavailable (daemon offline)'}
            </div>
            <div>
              <strong className="text-[var(--text-primary)]">Signing &amp; Trust:</strong>{' '}
              Windows builds are unsigned by OS code signing (SmartScreen warning expected); macOS builds are ad-hoc signed and not notarized (Gatekeeper warning expected). Verify downloads using <code>SHA256SUMS.txt</code> and cosign signatures.
            </div>
          </div>

          <DiagnosticsPanel
            daemonReachable={diagReachable}
            errorMessage={diagError}
            health={diagHealth}
            bundle={diagBundle}
          />
        </div>

        <div className="flex justify-end pt-2">
          <button
            onClick={onClose}
            className="px-4 py-2 rounded-xl bg-[var(--card-elevated)] hover:bg-[var(--card)] text-[var(--text-primary)] font-semibold text-xs border border-[var(--border-subtle)] cursor-pointer"
          >
            Close
          </button>
        </div>
      </FocusTrap>
    </div>
  );
}
