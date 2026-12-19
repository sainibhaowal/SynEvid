/**
 * Phase 11 (P11-09) — Honest diagnostics view-model.
 * Renders only live daemon health/bundle data; absent fields display explicit
 * "not measured" or "unavailable" labels — never synthesized numbers.
 */

export interface DiagnosticsLogEntry {
  timestamp: string;
  severity: string;
  class?: string;
  component: string;
  operation_id: string;
  request_id: string;
  status: string;
  error_code: string | null;
  duration_ms: number | null;
  budget_ms: number | null;
  budget_exhausted: boolean;
  message: string;
}

export interface DiagnosticsHealthPayload {
  status?: string;
  version?: string;
  daemon?: string;
  uptime_secs?: number;
  live_queue_depth?: number;
  last_event_seq?: number;
  storage_recovery?: { error_code?: string; message?: string } | null;
}

export interface DiagnosticsBundlePayload {
  manifest?: {
    format?: string;
    created_by?: string;
    redactions?: Record<string, number>;
  };
  health?: DiagnosticsHealthPayload;
  log_tail?: DiagnosticsLogEntry[];
  evidence_digest?: string;
}

export type DiagnosticsViewState = 'ready' | 'empty' | 'error' | 'no-daemon';

export interface DiagnosticsViewModel {
  state: DiagnosticsViewState;
  statusLabel: string;
  versionLabel: string;
  uptimeLabel: string;
  queueDepthLabel: string;
  lastEventSeqLabel: string;
  digestLabel: string;
  recoveryAction: string | null;
  logTail: DiagnosticsLogEntry[];
  redactionTotal: number;
}

export function buildDiagnosticsViewModel(input: {
  daemonReachable: boolean;
  errorMessage?: string | null;
  health?: DiagnosticsHealthPayload | null;
  bundle?: DiagnosticsBundlePayload | null;
}): DiagnosticsViewModel {
  if (!input.daemonReachable) {
    return {
      state: 'no-daemon',
      statusLabel: 'unavailable',
      versionLabel: 'unavailable',
      uptimeLabel: 'not measured',
      queueDepthLabel: 'not measured',
      lastEventSeqLabel: 'not measured',
      digestLabel: 'unavailable',
      recoveryAction: 'Start the local daemon (autopsy-daemon or synevid-ui) and refresh.',
      logTail: [],
      redactionTotal: 0,
    };
  }

  if (input.errorMessage) {
    return {
      state: 'error',
      statusLabel: 'ERROR',
      versionLabel: input.health?.version ?? 'unavailable',
      uptimeLabel:
        typeof input.health?.uptime_secs === 'number'
          ? `${input.health.uptime_secs}s`
          : 'not measured',
      queueDepthLabel:
        typeof input.health?.live_queue_depth === 'number'
          ? String(input.health.live_queue_depth)
          : 'not measured',
      lastEventSeqLabel:
        typeof input.health?.last_event_seq === 'number'
          ? String(input.health.last_event_seq)
          : 'not measured',
      digestLabel: 'unavailable',
      recoveryAction: input.errorMessage,
      logTail: [],
      redactionTotal: 0,
    };
  }

  const health = input.bundle?.health ?? input.health ?? null;
  const logTail = Array.isArray(input.bundle?.log_tail) ? input.bundle.log_tail : [];
  const redactionMap = input.bundle?.manifest?.redactions ?? {};
  const redactionTotal = Object.values(redactionMap).reduce(
    (sum, value) => sum + (typeof value === 'number' && value > 0 ? value : 0),
    0,
  );
  const recoveryAction = health?.storage_recovery?.message ?? null;

  return {
    state: logTail.length === 0 ? 'empty' : 'ready',
    statusLabel: health?.status ?? 'unavailable',
    versionLabel: health?.version ?? 'unavailable',
    uptimeLabel:
      typeof health?.uptime_secs === 'number' ? `${health.uptime_secs}s` : 'not measured',
    queueDepthLabel:
      typeof health?.live_queue_depth === 'number'
        ? String(health.live_queue_depth)
        : 'not measured',
    lastEventSeqLabel:
      typeof health?.last_event_seq === 'number' ? String(health.last_event_seq) : 'not measured',
    digestLabel: input.bundle?.evidence_digest ?? 'unavailable',
    recoveryAction,
    logTail,
    redactionTotal,
  };
}
