// Phase 8: Coverage Indicator Component
// Visual + textual coverage representation - color is never the only signal

'use client';

import React from 'react';
import type { CoverageSummary } from '../../viewmodels/types';

interface CoverageIndicatorProps {
  coverage: CoverageSummary;
  size?: 'sm' | 'md' | 'lg';
  showLegend?: boolean;
  className?: string;
}

const SEGMENTS = [
  { key: 'verified', label: 'Verified', color: '#16a34a' },
  { key: 'partial', label: 'Partial', color: '#f59e0b' },
  { key: 'unknown', label: 'Unknown', color: '#6b7280' },
  { key: 'unavailable', label: 'Unavailable', color: '#9ca3af' },
  { key: 'error', label: 'Error', color: '#ef4444' },
] as const;

export function CoverageIndicator({
  coverage,
  size = 'md',
  showLegend = true,
  className = '',
}: CoverageIndicatorProps) {
  const total = coverage.total || 1;
  const segments = SEGMENTS.map(s => ({
    ...s,
    value: coverage[s.key as keyof CoverageSummary] as number,
    percentage: Math.round((coverage[s.key as keyof CoverageSummary] as number) / total * 100),
  })).filter(s => s.value > 0);

  const sizeStyles = {
    sm: { height: 6, radius: 3, fontSize: '10px', gap: 4 },
    md: { height: 10, radius: 5, fontSize: '12px', gap: 8 },
    lg: { height: 16, radius: 8, fontSize: '14px', gap: 12 },
  }[size];

  return (
    <div className={`coverage-indicator ${className}`} role="img" aria-label={`Coverage: ${coverage.percentageVerified}% verified, ${coverage.partial} partial, ${coverage.unknown} unknown`}>
      <div
        className="coverage-bar"
        style={{
          display: 'flex',
          height: sizeStyles.height,
          borderRadius: sizeStyles.radius,
          overflow: 'hidden',
          backgroundColor: '#e5e7eb',
          gap: 0,
        }}
      >
        {segments.map((seg, i) => (
          <div
            key={seg.key}
            style={{
              flex: seg.percentage / 100,
              backgroundColor: seg.color,
              minWidth: seg.percentage > 0 ? '2px' : 0,
              transition: 'flex 0.3s ease',
            }}
            title={`${seg.label}: ${seg.value} (${seg.percentage}%)`}
            aria-label={`${seg.label}: ${seg.value} (${seg.percentage}%)`}
          />
        ))}
        {segments.length === 0 && (
          <div style={{ flex: 1, backgroundColor: '#d1d5db' }} title="No data" aria-label="No coverage data" />
        )}
      </div>

      <div className="coverage-text" style={{ marginTop: 4, fontSize: sizeStyles.fontSize, fontWeight: 500 }}>
        <span style={{ color: '#166534' }}>{coverage.percentageVerified}% Verified</span>
        {coverage.partial > 0 && <span style={{ marginLeft: 8, color: '#92400e' }}>{coverage.partial} Partial</span>}
        {coverage.unknown > 0 && <span style={{ marginLeft: 8, color: '#374151' }}>{coverage.unknown} Unknown</span>}
        {coverage.error > 0 && <span style={{ marginLeft: 8, color: '#991b1b' }}>{coverage.error} Error</span>}
        <span style={{ marginLeft: 8, color: '#6b7280' }}>of {total} total</span>
      </div>

      {showLegend && segments.length > 0 && (
        <ul className="coverage-legend" style={{ display: 'flex', flexWrap: 'wrap', gap: sizeStyles.gap, marginTop: 8, padding: 0, listStyle: 'none', fontSize: sizeStyles.fontSize }}>
          {segments.map(seg => (
            <li key={seg.key} style={{ display: 'flex', alignItems: 'center', gap: 4 }}>
              <span
                style={{
                  width: 12,
                  height: 12,
                  borderRadius: 2,
                  backgroundColor: seg.color,
                  border: '1px solid rgba(0,0,0,0.1)',
                }}
                aria-hidden="true"
              />
              <span>{seg.label} ({seg.value})</span>
            </li>
          ))}
        </ul>
      )}
    </div>
  );
}

// Alternative: Circular progress for dashboards
interface CircularCoverageProps {
  coverage: CoverageSummary;
  size?: number;
  strokeWidth?: number;
}

export function CircularCoverage({ coverage, size = 60, strokeWidth = 6 }: CircularCoverageProps) {
  const percentage = coverage.percentageVerified;
  const radius = (size - strokeWidth) / 2;
  const circumference = 2 * Math.PI * radius;
  const offset = circumference - (percentage / 100) * circumference;

  return (
    <div className="circular-coverage" role="img" aria-label={`Coverage: ${percentage}% verified`} style={{ width: size, height: size }}>
      <svg width={size} height={size} style={{ transform: 'rotate(-90deg)' }}>
        <circle
          cx={size / 2}
          cy={size / 2}
          r={radius}
          fill="none"
          stroke="#e5e7eb"
          strokeWidth={strokeWidth}
        />
        <circle
          cx={size / 2}
          cy={size / 2}
          r={radius}
          fill="none"
          stroke="#16a34a"
          strokeWidth={strokeWidth}
          strokeDasharray={circumference}
          strokeDashoffset={offset}
          strokeLinecap="round"
          style={{ transition: 'stroke-dashoffset 0.5s ease' }}
        />
      </svg>
      <div className="circular-label" style={{
        position: 'absolute',
        top: 0,
        left: 0,
        right: 0,
        bottom: 0,
        display: 'flex',
        flexDirection: 'column',
        alignItems: 'center',
        justifyContent: 'center',
        pointerEvents: 'none',
      }}>
        <span style={{ fontSize: size * 0.25, fontWeight: 700, color: '#166534' }}>{percentage}%</span>
        <span style={{ fontSize: size * 0.12, color: '#6b7280' }}>Verified</span>
      </div>
    </div>
  );
}