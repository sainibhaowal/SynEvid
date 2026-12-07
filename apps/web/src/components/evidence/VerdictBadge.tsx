// Phase 8: Verdict Badge Component
// Color is NEVER the only status signal - includes text, icon, and aria-label

'use client';

import React from 'react';
import type { Verdict } from '../../types/evidence-envelope';

interface VerdictBadgeProps {
  verdict: Verdict;
  size?: 'sm' | 'md' | 'lg';
  showIcon?: boolean;
  className?: string;
}

const VERDICT_CONFIG: Record<Verdict, { label: string; icon: string; color: string; bgColor: string }> = {
  PASS: { label: 'Pass', icon: '✓', color: '#166534', bgColor: '#dcfce7' },
  FAIL: { label: 'Fail', icon: '✕', color: '#991b1b', bgColor: '#fee2e2' },
  WARN: { label: 'Warn', icon: '⚠', color: '#92400e', bgColor: '#fef3c7' },
  PARTIAL: { label: 'Partial', icon: '◐', color: '#7c2d12', bgColor: '#fed7aa' },
  UNKNOWN: { label: 'Unknown', icon: '?', color: '#374151', bgColor: '#e5e7eb' },
  ERROR: { label: 'Error', icon: '✕', color: '#991b1b', bgColor: '#fee2e2' },
  UNAVAILABLE: { label: 'Unavailable', icon: '—', color: '#374151', bgColor: '#e5e7eb' },
};

const SIZE_CLASSES = {
  sm: 'px-2 py-0.5 text-xs',
  md: 'px-3 py-1 text-sm',
  lg: 'px-4 py-1.5 text-base',
};

export function VerdictBadge({
  verdict,
  size = 'md',
  showIcon = true,
  className = '',
}: VerdictBadgeProps) {
  const config = VERDICT_CONFIG[verdict] ?? VERDICT_CONFIG.UNKNOWN;

  return (
    <span
      className={`verdict-badge inline-flex items-center gap-1.5 rounded-full font-medium ${SIZE_CLASSES[size]} ${className}`}
      style={{
        color: config.color,
        backgroundColor: config.bgColor,
        border: `1px solid ${config.color}40`,
      }}
      role="status"
      aria-label={`Verdict: ${config.label}`}
      data-testid={`verdict-badge-${verdict.toLowerCase()}`}
    >
      {showIcon && <span aria-hidden="true">{config.icon}</span>}
      <span>{config.label}</span>
    </span>
  );
}

// Convenience: Verdict with tooltip for accessibility
interface VerdictWithTooltipProps extends VerdictBadgeProps {
  tooltip?: string;
}

export function VerdictWithTooltip({
  verdict,
  tooltip,
  ...props
}: VerdictWithTooltipProps) {
  const config = VERDICT_CONFIG[verdict] ?? VERDICT_CONFIG.UNKNOWN;

  return (
    <div className="relative inline-block" tabIndex={0} role="tooltip" aria-label={tooltip ?? config.label}>
      <VerdictBadge verdict={verdict} {...props} />
      {tooltip && (
        <div className="absolute bottom-full left-1/2 -translate-x-1/2 mb-2 px-3 py-2 text-xs text-white bg-gray-900 rounded shadow-lg whitespace-nowrap opacity-0 pointer-events-none transition-opacity group-hover:opacity-100">
          {tooltip}
        </div>
      )}
    </div>
  );
}