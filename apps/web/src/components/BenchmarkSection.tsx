'use client';

import React from 'react';
import { Check, ShieldAlert, X } from 'lucide-react';

/**
 * Phase 10 honesty correction (2026-12-13): this section previously asserted
 * numeric recall results and a passed-gate claim from the legacy RQ benchmark.
 * Those results were withdrawn as not evaluable in
 * `docs/evidence/108-impact-benchmark-integrity-audit.md` (incomplete oracles,
 * answer-key leakage by comparators). Withdrawn numbers must never be shown
 * as current measurements, so the recall bars are gone. The capability matrix
 * below is qualitative only and carries no performance measurement.
 */
export default function BenchmarkSection() {
  return (
    <section className="py-24 max-w-7xl mx-auto px-6">
      <div className="text-center max-w-3xl mx-auto mb-16">
        <div className="inline-flex items-center space-x-2 px-3 py-1 rounded-full border border-amber-500/30 bg-amber-950/20 text-amber-400 text-xs font-mono uppercase tracking-wider mb-4">
          <ShieldAlert className="w-3.5 h-3.5 mr-1" />
          <span>Impact Benchmark: Not Evaluable</span>
        </div>
        <h2 className="text-3xl sm:text-5xl font-extrabold text-white tracking-tight mb-4">
          No Current Accuracy Claim
        </h2>
        <p className="text-gray-400 text-base sm:text-lg">
          The legacy recall comparison was withdrawn after an integrity audit found
          incomplete task oracles and answer-key leakage in the comparators
          (evidence 108). No recall, precision, or F1 figure is claimed here until a
          benchmark with independently adjudicated ground truth exists. Performance
          is reported separately from measured latency samples, never as a target.
        </p>
      </div>

      {/* Capability Matrix (qualitative; no numeric performance claims) */}
      <div className="max-w-5xl mx-auto rounded-2xl border border-white/10 bg-[#070b13] overflow-hidden shadow-2xl">
        <div className="overflow-x-auto">
          <table className="w-full text-left border-collapse text-sm">
            <thead>
              <tr className="border-b border-white/10 bg-white/[0.02]">
                <th className="p-4 sm:p-5 font-mono text-xs uppercase text-gray-400">Capability</th>
                <th className="p-4 sm:p-5 font-mono text-xs uppercase text-gray-400">LLM Self-Inspection</th>
                <th className="p-4 sm:p-5 font-mono text-xs uppercase text-gray-400">Static Linters</th>
                <th className="p-4 sm:p-5 font-mono text-xs uppercase text-cyan-400 bg-cyan-950/20">
                  SynEvid (Code Autopsy)
                </th>
              </tr>
            </thead>
            <tbody className="divide-y divide-white/5">
              <tr>
                <td className="p-4 sm:p-5 font-semibold text-white">Repeatability Guarantee</td>
                <td className="p-4 sm:p-5 text-red-400/90 flex items-center gap-1.5">
                  <X className="w-4 h-4 shrink-0" /> Stochastic &amp; Hallucinates
                </td>
                <td className="p-4 sm:p-5 text-yellow-400/90">Partial (Cache/Clock dependent)</td>
                <td className="p-4 sm:p-5 text-green-400 font-bold bg-cyan-950/10 flex items-center gap-1.5">
                  <Check className="w-4 h-4 shrink-0" /> 100/100 Byte-Identical BLAKE3
                </td>
              </tr>
              <tr>
                <td className="p-4 sm:p-5 font-semibold text-white">Transitive Blast Radius</td>
                <td className="p-4 sm:p-5 text-red-400/90 flex items-center gap-1.5">
                  <X className="w-4 h-4 shrink-0" /> Misses deep callers
                </td>
                <td className="p-4 sm:p-5 text-gray-400">Direct file-level only</td>
                <td className="p-4 sm:p-5 text-cyan-300 font-medium bg-cyan-950/10 flex items-center gap-1.5">
                  <Check className="w-4 h-4 shrink-0" /> Petgraph BFS + SCC Condensation
                </td>
              </tr>
              <tr>
                <td className="p-4 sm:p-5 font-semibold text-white">Dynamic Code Handling</td>
                <td className="p-4 sm:p-5 text-red-400/90 flex items-center gap-1.5">
                  <X className="w-4 h-4 shrink-0" /> Silent ungrounded pass
                </td>
                <td className="p-4 sm:p-5 text-gray-400">Silently ignored</td>
                <td className="p-4 sm:p-5 text-green-400 font-bold bg-cyan-950/10 flex items-center gap-1.5">
                  <Check className="w-4 h-4 shrink-0" /> Honest CoverageState::Unknown
                </td>
              </tr>
              <tr>
                <td className="p-4 sm:p-5 font-semibold text-white">Network &amp; Sandbox Security</td>
                <td className="p-4 sm:p-5 text-yellow-400/90">Requires cloud API tokens</td>
                <td className="p-4 sm:p-5 text-gray-400">Varies</td>
                <td className="p-4 sm:p-5 text-cyan-300 font-medium bg-cyan-950/10 flex items-center gap-1.5">
                  <Check className="w-4 h-4 shrink-0" /> 100% Offline (0 sockets, 0 procs)
                </td>
              </tr>
            </tbody>
          </table>
        </div>
      </div>
    </section>
  );
}
