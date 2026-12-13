/** TypeScript view of the Rust command/evidence protocol used by the MCP adapter. */
export type Verdict =
  | 'PASS'
  | 'FAIL'
  | 'WARN'
  | 'PARTIAL'
  | 'UNKNOWN'
  | 'ERROR'
  | 'UNAVAILABLE';

export type CoverageState = 'verified' | 'partial' | 'unknown' | 'unavailable' | 'error';

export interface EvidenceReceipt {
  algorithm: string;
  digest: string;
  source: string;
  test_reference: string;
  timestamp: string;
  engine_version: string;
  adapter_versions: Record<string, string>;
}

export interface EvidenceEnvelope {
  command_id: string;
  operation_id: string;
  repository_id: string | null;
  canonical_path: string | null;
  snapshot_id?: string | null;
  session_id?: string | null;
  workflow_id?: string | null;
  event_seq?: number | null;
  verdict: Verdict;
  coverage_state: CoverageState;
  warnings: string[];
  latency_ms: number | null;
  /** Phase 10 client-requested budget (ms); null when none requested. Never a measurement. */
  budget_ms?: number | null;
  /** Phase 10: true iff measured latency exceeded the requested budget. */
  budget_exhausted?: boolean;
  blake3_digest: string;
  evidence_receipt: EvidenceReceipt;
  payload: Record<string, unknown>;
  repair?: {
    what_failed: string;
    why: string;
    next_action: string;
  };
  [key: string]: unknown;
}
