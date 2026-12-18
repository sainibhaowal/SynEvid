// SynEvid Reactive Engine & Daemon API Client (v0.6.0)
// Connects to local daemon on http://127.0.0.1:3333 (autopsy-daemon)

import type { 
  Verdict, 
  CoverageState, 
  EvidenceReceipt,
  CommandRequest,
  CommandResponse,
  ClientType,
  OutputFormat,
  CancellationToken,
  EventRecord,
  RuntimeLease,
  RuntimeConnectRequest,
  RuntimeHeartbeatRequest,
  RuntimeDisconnectRequest,
  CommandDefinition,
  OFFLINE_COMMANDS,
  supportsOffline
} from '@/types/command-protocol';

import type { EvidenceEnvelope } from '@/types/evidence-envelope';

export interface GitMutationResult {
  success: boolean;
  status: string;
  action: string;
  new_commit_oid?: string | null;
  undo_checkpoint_id?: string | null;
  message: string;
  error?: string | null;
}

export interface CommitGalaxyNode {
  oid: string;
  short_oid: string;
  parents: string[];
  author_name: string;
  author_email: string;
  timestamp: number;
  summary: string;
  lane: number;
  is_head: boolean;
  branches?: string[];
  branch_names?: string[];
  tags?: string[];
  symbols_modified: number;
  symbols_added?: number;
  symbols_deleted?: number;
  blast_radius_score: number;
  heuristic_verdict?: 'PASS' | 'WARN' | 'UNKNOWN' | string;
  semantic_verdict?: 'PASS' | 'WARN' | 'BREAKING' | 'UNKNOWN' | string;
  coverage_state?: string;
  evidence_kind?: 'file_heuristic' | 'semantic' | string;
  verdict?: 'PASS' | 'WARN' | 'BREAKING' | 'UNKNOWN' | string;
  verification_verdict?: 'PASS' | 'WARN' | 'BREAKING' | 'UNKNOWN' | string;
}

export interface BranchRef {
  name: string;
  target_oid: string;
  is_active: boolean;
}

export interface TagRef {
  name: string;
  target_oid: string;
}

export interface GitGalaxy {
  repo_id: string;
  head_oid: string | null;
  active_branch: string | null;
  total_commits: number;
  commits: CommitGalaxyNode[];
  branches: BranchRef[];
  tags: TagRef[];
  error?: string;
}

export interface TimeTravelNode {
  id: string;
  x: number;
  y: number;
  z: number;
  cluster_id: number;
  diff_status: 'added' | 'modified' | 'unchanged' | 'deleted';
  file_path?: string;
  kind?: string;
  start_line?: number;
  end_line?: number;
}

export interface TimeTravelEdge {
  source: string;
  target: string;
  kind: string;
}

export interface TimeTravelVisualFrame {
  oid: string;
  short_oid: string;
  summary: string;
  timestamp: number;
  dimensions: '2D' | '3D';
  node_count: number;
  edge_count: number;
  nodes: TimeTravelNode[];
  edges: TimeTravelEdge[];
  added_files: string[];
  modified_files: string[];
  deleted_files: string[];
  coverage_state?: string;
  result_digest?: string;
  error?: string;
}

export interface SemanticDiffReport {
  base_oid: string;
  head_oid: string;
  added_files: string[];
  modified_files: string[];
  deleted_files: string[];
  total_changed_files: number;
  blast_radius_score: number;
  verdict: 'PASS' | 'WARN' | 'BREAKING' | 'UNKNOWN';
  drifted_contracts: string[];
  result_digest?: string;
  direct_symbols?: string[];
  impacted_boundary?: string[];
  symbol_deltas?: unknown[];
  contract_deltas?: unknown[];
  edge_deltas?: unknown[];
  coverage_state?: string;
}

export interface BlameLine {
  line: number;
  text: string;
  commit_oid: string;
  author: string;
  timestamp: number;
  sequence: number;
  blast_radius_score: number;
}

export interface BlameReport {
  path: string;
  lines: BlameLine[];
  coverage_state: string;
  result_digest: string;
}

export interface FileStatusItem {
  path: string;
  status: 'modified' | 'untracked' | 'staged' | 'deleted' | 'ignored';
  added_lines: number;
  deleted_lines: number;
}

export interface GitStatusReport {
  branch: string;
  head_oid: string | null;
  staged: FileStatusItem[];
  unstaged: FileStatusItem[];
  untracked: FileStatusItem[];
  deleted: FileStatusItem[];
  ignored: string[];
  is_clean: boolean;
  total_uncommitted: number;
  error?: string;
}

export interface DiffLine {
  kind: 'add' | 'del' | 'ctx';
  old_line?: number;
  new_line?: number;
  text: string;
}

export interface ForensicSession {
  session_id: string;
  repo_id: string;
  actor_kind: 'AI_AGENT' | 'HUMAN_USER' | 'CI_WORKFLOW' | string;
  actor_name: string;
  baseline_snap_id: string;
  current_snap_id: string;
  files_touched_count: number;
  total_events_count: number;
  status: 'ACTIVE' | 'VERIFIED_PASS' | 'BLOCKED_FAIL' | 'CLOSED' | string;
}

export interface ForensicSessionsResponse {
  sessions: ForensicSession[];
}

export interface ForensicWorkflow {
  workflow_id: string;
  session_id: string;
  name: string;
  workflow_type: string;
  status: 'RUNNING' | 'COMPLETED' | 'FAILED' | string;
  start_event_seq: number;
  end_event_seq?: number | null;
}

export interface TrajectoryEvent {
  event_seq: number;
  session_id: string;
  job_id?: string | null;
  workflow_id?: string | null;
  event_type: string;
  target_symbol?: string | null;
  target_file?: string | null;
  before_snap_id?: string | null;
  after_snap_id?: string | null;
  verdict: 'PASS' | 'FAIL' | 'WARN' | 'INFO' | string;
  summary: string;
  evidence_json: string;
  blake3_receipt: string;
  tokens_spent: number;
  tokens_saved: number;
}

export interface AiSessionLedger {
  session_id: string;
  queries_count: number;
  tokens_spent: number;
  tokens_saved: number;
  cache_hits: number;
  cache_misses: number;
}

export interface TimelineResponse {
  session: ForensicSession;
  workflows: ForensicWorkflow[];
  events: TrajectoryEvent[];
  ledger?: AiSessionLedger;
}

export interface AiConfigSnippetResponse {
  client: string;
  file_name: string;
  config_json: string;
  instruction: string;
}

export type AnalyticsReportFormat = 'json' | 'markdown' | 'html' | 'sarif' | 'bundle';

export interface AnalyticsReportEnvelope {
  format: AnalyticsReportFormat;
  filename: string;
  content_type: string;
  digest: string;
  content: string;
  report?: Record<string, unknown> | null;
}

export interface AnalyticsReportReceipt {
  report_id: string;
  repository_id: string;
  snapshot_id: string;
  format: string;
  report: Record<string, unknown> | null;
  evidence_digest: string;
  created_at: number;
  schema_version: string;
}

export interface AnalyticsReportHistoryEntry {
  report_id: string;
  repository_id: string;
  snapshot_id: string;
  format: string;
  evidence_digest: string;
  created_at: number;
  schema_version: string;
}

export interface FileDiffReport {
  path: string;
  status: string;
  old_content: string;
  new_content: string;
  diff_lines: DiffLine[];
  total_additions: number;
  total_deletions: number;
}

export interface TagRequest {
  tag_name: string;
  target_oid?: string;
  message?: string;
  action?: 'create' | 'delete';
}

export interface MergeRequest {
  source_branch: string;
  strategy?: string;
}

export interface CheckoutRequest {
  target: string;
  detach?: boolean;
}

export interface RevertRequest {
  commit_oid: string;
}

export interface BisectRequest {
  start_oid: string;
  end_oid: string;
  rule_id?: string;
}

export interface BisectReport {
  breaking_commit_oid: string | null;
  breaking_summary: string;
  breaking_author: string;
  breaking_timestamp: number;
  verdict: string;
  drifted_symbols: string[];
  commits_evaluated: number;
  total_scanned: number;
}

export interface TerminalExecResponse {
  command: string;
  stdout: string;
  stderr: string;
  exit_code: number;
}

export interface RepoRecord {
  repo_id: string;
  root_path: string;
  display_name: string;
  active_branch?: string;
  languages_json?: string;
  last_indexed_seq?: number;
}

export interface RepoFileItem {
  path: string;
  name: string;
  ext: string;
  dir: string;
  status: 'verified' | 'impacted';
}

export interface RepoFilesResponse {
  repo_id: string;
  total_files: number;
  files: RepoFileItem[];
}

export interface Capabilities {
  languages: string[];
  resolvers: string[];
  layouts: string[];
  gates?: string[];
  storage_engine?: string;
  error?: string;
  coverage_state?: 'verified' | 'partial' | 'unknown' | 'unavailable' | string;
}

export interface FsDirectoryEntry {
  name: string;
  path: string;
  is_dir: boolean;
  is_git_repo: boolean;
}

export interface FsPreset {
  label: string;
  path: string;
}

export interface FsBrowseResponse {
  current_path: string;
  parent_path: string | null;
  is_git_repo: boolean;
  directories: FsDirectoryEntry[];
  quick_presets: FsPreset[];
  error_code?: string;
  error?: string;
  requested_path?: string;
}

export interface UniverseNode {
  id: string;
  x: number;
  y: number;
  z?: number;
  cluster_id?: number;
  label?: string;
  kind?: string;
  file_path?: string;
  start_line?: number;
  end_line?: number;
  status?: string;
  caller_count?: number;
  callee_count?: number;
}

export interface UniverseEdge {
  id?: string;
  source: string;
  target: string;
  kind: string;
  source_file?: string;
  source_line?: number;
  source_col?: number;
  target_file?: string;
  target_line?: number;
  confidence?: string;
}

export interface GraphUniverse {
  repo_id: string;
  snapshot_id?: string;
  dimensions: '2D' | '3D';
  coverage_state?: string;
  node_count: number;
  edge_count: number;
  total_node_count?: number;
  total_edge_count?: number;
  is_truncated?: boolean;
  nodes: UniverseNode[];
  edges: UniverseEdge[];
}

export interface SourceFileResponse {
  repo_id: string;
  file_path: string;
  content: string;
  size_bytes: number;
  coverage_state: string;
}

export interface GraphNodeRow {
  snapshot_id: string;
  stable_id: string;
  node_kind: string;
  qualified_name: string;
  file_path: string;
  start_line: number;
  end_line: number;
  signature_hash: string;
  visibility: string;
  is_exported: boolean;
  is_dead_code: boolean;
  coverage_state: string;
}

export interface GraphEdgeRow {
  snapshot_id: string;
  edge_id: string;
  source_stable_id: string;
  target_stable_id: string;
  edge_kind: string;
  source_file: string;
  source_line: number;
  source_col: number;
  target_file: string;
  target_line: number;
  confidence: string;
}

export interface EgoNetwork {
  target_node: GraphNodeRow | null;
  incoming_callers: GraphEdgeRow[];
  outgoing_callees: GraphEdgeRow[];
  coverage_state?: string;
}

export interface DamagedCallerItem {
  stable_id: string;
  file_path: string;
  calling_line: number;
  calling_col: number;
  diagnostic: string;
  severity: string;
}

export interface DeadSymbolItem {
  stable_id: string;
  file_path: string;
  line: number;
  diagnostic: string;
}

export interface SimulateEditResponse {
  repo_id: string;
  verdict: string;
  coverage_state: string;
  coverage_note?: string | null;
  baseline_snapshot_id?: string | null;
  candidate_snapshot_id?: string | null;
  impacted_entities: string[];
  impact_truncated: boolean;
  damaged_callers: DamagedCallerItem[];
  newly_dead_symbols: DeadSymbolItem[];
  broken_imports: string[];
  syntax_errors: string[];
  computation_latency_ms: number | null;
  /** Phase 10: client-requested budget (ms) echoed by the daemon; absent/null = none requested. */
  budget_ms?: number | null;
  /** Phase 10: true when measured latency exceeded the requested budget. */
  budget_exhausted?: boolean;
}

export interface InvariantFinding {
  rule_id: string;
  status: 'pass' | 'fail' | 'unknown';
  severity: 'error' | 'warning' | 'info';
  message: string;
  entities?: string[];
  locations?: Array<{ path: string; line?: number }>;
}

export interface TrajectoryRun {
  session_id: string;
  exit_code: number;
  report_digest?: string;
  started_snapshot?: string;
  completed_snapshot?: string;
  steps?: Array<{ action: string; status: string }>;
  next_agent_guidance?: string;
}

export interface DaemonLiveEvent {
  seq_id: number;
  event_type: string;
  timestamp_epoch_ms: number;
  repo_id: string;
  payload: Record<string, unknown>;
  /** Wire aliases accepted from the daemon's SSE/JSON replay contract. */
  event?: string;
  data?: Record<string, unknown>;
}

export function normalizeCrossPlatformPath(rawPath: string): string {
  if (!rawPath) return '';
  let p = rawPath.trim();
  if ((p.startsWith('"') && p.endsWith('"')) || (p.startsWith("'") && p.endsWith("'"))) {
    p = p.slice(1, -1).trim();
  }

  // Keep the user's OS path intact. The daemon is authoritative for translating
  // Windows, WSL, and POSIX paths because the correct representation depends on
  // where the daemon is running. Converting C:\\... to /mnt/c/... in the web
  // client breaks native Windows Electron launches.
  return p.replace(/\\/g, '/');
}

export class SynevidApiClient {
  private baseUrl: string;
  private readonly clientId = 'ui:web';
  private runtimeLeaseId = '';
  private runtimeConnectInFlight: Promise<void> | null = null;

  private static readonly SIMULATION_TIMEOUT_MS = 60_000;

  constructor(baseUrl?: string) {
    if (typeof window !== 'undefined') {
      const queryUrl = new URL(window.location.href).searchParams.get('synevid_daemon');
      this.baseUrl = baseUrl || queryUrl || localStorage.getItem('synevid_api_url') || 'http://127.0.0.1:3333';
    } else {
      this.baseUrl = baseUrl || 'http://127.0.0.1:3333';
    }
  }

  public getBaseUrl(): string {
    return this.baseUrl;
  }

  public setBaseUrl(url: string): void {
    this.baseUrl = url;
    if (typeof window !== 'undefined') {
      localStorage.setItem('synevid_api_url', url);
    }
  }

  private getLoopbackToken(): string | undefined {
    if (typeof window === 'undefined') return undefined;
    const bridge = (window as any).synevidDesktop;
    const token = bridge?.getDaemonToken?.();
    return typeof token === 'string' ? token : undefined;
  }

  private async fetchWithTimeout<T>(path: string, options?: RequestInit, timeoutMs = 15000): Promise<T> {
    const controller = new AbortController();
    const id = setTimeout(() => controller.abort(), timeoutMs);

    const headers: Record<string, string> = {};
    if (options?.body) {
      headers['Content-Type'] = 'application/json';
    }
    if (options?.headers) {
      Object.assign(headers, options.headers);
    }
    const token = this.getLoopbackToken();
    if (token && !headers.Authorization) {
      headers.Authorization = `Bearer ${token}`;
    }
    headers['X-Synevid-Client-Id'] = this.clientId;
    headers['X-Synevid-Client-Type'] = 'ui';
    if (this.runtimeLeaseId) headers['X-Synevid-Lease-Id'] = this.runtimeLeaseId;

    try {
      const res = await fetch(`${this.baseUrl}${path}`, {
        ...options,
        signal: controller.signal,
        headers,
      });
      clearTimeout(id);
      if (!res.ok) {
        throw new Error(`HTTP ${res.status}: ${res.statusText}`);
      }
      return (await res.json()) as T;
    } catch (err) {
      clearTimeout(id);
      throw err;
    }
  }

  public async getStatus() {
    try {
      const status = await this.fetchWithTimeout<{
        snapshot_id: string;
        repo_root: string;
        repo_name?: string;
        active_repo_id?: string;
        coverage_state: string;
        files_scanned: number;
        symbol_count: number;
        edge_count: number;
        daemon_connection?: string;
        last_event_seq?: number;
        freshness?: string;
        storage_health?: string;
        version: string;
        daemon_id?: string;
        session_id?: string | null;
        lease_id?: string | null;
        runtime?: Record<string, unknown>;
        runtime_error?: string;
        error?: string;
      }>('/api/v1/status');
      if (status.active_repo_id && !this.runtimeLeaseId) {
        try {
          await this.ensureRuntime(status.active_repo_id, status.session_id || undefined);
        } catch (error) {
          status.runtime_error = error instanceof Error ? error.message : String(error);
        }
      }
      return status;
    } catch {
      return {
        snapshot_id: 'no-active-snapshot',
        repo_root: '',
        repo_name: '',
        active_repo_id: '',
        coverage_state: 'Unconnected',
        files_scanned: 0,
        symbol_count: 0,
        edge_count: 0,
        daemon_connection: 'unavailable',
        last_event_seq: 0,
        freshness: 'unavailable',
        storage_health: 'unavailable',
        version: 'unknown',
        error: 'UNAVAILABLE: SynEvid daemon status could not be read',
      };
    }
  }

  private async ensureRuntime(repositoryId: string, sessionId?: string): Promise<void> {
    if (this.runtimeLeaseId) return;
    if (this.runtimeConnectInFlight) return this.runtimeConnectInFlight;
    this.runtimeConnectInFlight = this.fetchWithTimeout<{ lease_id?: string }>('/api/v1/runtime/connect', {
      method: 'POST',
      body: JSON.stringify({
        client_id: this.clientId,
        client_type: 'ui',
        repository_id: repositoryId,
        session_id: sessionId,
      }),
    }).then((response) => {
      if (typeof response.lease_id !== 'string' || !response.lease_id) {
        throw new Error('ERR-RUNTIME-500: daemon did not return a UI runtime lease');
      }
      this.runtimeLeaseId = response.lease_id;
    }).finally(() => {
      this.runtimeConnectInFlight = null;
    });
    return this.runtimeConnectInFlight;
  }

  public async getCapabilities(): Promise<Capabilities> {
    try {
      return await this.fetchWithTimeout<Capabilities>('/api/v1/capabilities');
    } catch (error: unknown) {
      return {
        languages: [],
        resolvers: [],
        layouts: [],
        gates: [],
        storage_engine: 'unavailable',
        coverage_state: 'unavailable',
        error: error instanceof Error ? error.message : 'Capabilities are unavailable because the daemon request failed.',
      };
    }
  }

  public async listRepos(): Promise<RepoRecord[]> {
    try {
      const payload = await this.fetchWithTimeout<RepoRecord[] | { data?: RepoRecord[] }>('/api/v1/repos/list');
      return Array.isArray(payload) ? payload : (Array.isArray(payload.data) ? payload.data : []);
    } catch {
      return [];
    }
  }

  public async connectRepo(rootPath: string, displayName?: string) {
    const normalized = normalizeCrossPlatformPath(rootPath);
    return await this.fetchWithTimeout<{ status: string; repo_id?: string; display_name?: string; error?: string }>(
      '/api/v1/repos/connect',
      {
        method: 'POST',
        body: JSON.stringify({ root_path: normalized, display_name: displayName }),
      }
    );
  }

  public async switchRepo(repoId: string) {
    return await this.fetchWithTimeout<{ status: string; active_repo?: RepoRecord }>(
      '/api/v1/repos/switch',
      {
        method: 'POST',
        body: JSON.stringify({ repo_id: repoId }),
      }
    );
  }

  public async removeRepo(repoId: string) {
    return await this.fetchWithTimeout<{ status: string; repo_id?: string; error?: string }>(
      '/api/v1/repos/remove',
      {
        method: 'POST',
        body: JSON.stringify({ repo_id: repoId }),
      }
    );
  }

  public async getFiles(): Promise<RepoFilesResponse> {
    try {
      return await this.fetchWithTimeout<RepoFilesResponse>('/api/v1/files');
    } catch {
      return {
        repo_id: 'default',
        total_files: 0,
        files: [],
      };
    }
  }

  public async browseFilesystem(targetPath?: string): Promise<FsBrowseResponse> {
    try {
      const normalized = targetPath ? normalizeCrossPlatformPath(targetPath) : '';
      const q = normalized ? `?path=${encodeURIComponent(normalized)}` : '';
      return await this.fetchWithTimeout<FsBrowseResponse>(`/api/v1/fs/browse${q}`);
    } catch {
      return {
        current_path: '',
        parent_path: null,
        is_git_repo: false,
        directories: [],
        quick_presets: [],
        error_code: 'ERR-FS-002',
        error: targetPath
          ? 'Unable to browse the selected directory: ' + targetPath
          : 'Unable to browse the selected directory.',
        requested_path: targetPath || '',
      };
    }
  }

  public async getUniverse(dim: '2D' | '3D' = '3D'): Promise<GraphUniverse> {
    const q = dim === '2D' ? '?dim=2d' : '?dim=3d';
    const raw = await this.fetchWithTimeout<any>(`/api/v1/graph/universe${q}`, undefined, 20000);
    if (raw.error_code || raw.error) {
      throw new Error(String(raw.error || raw.error_code));
    }
    const rawNodes = raw.nodes;
    const entries: Array<[string, Record<string, unknown>]> = Array.isArray(rawNodes)
      ? rawNodes.map((node: Record<string, unknown>) => [String(node.id ?? ''), node])
      : rawNodes && typeof rawNodes === 'object'
      ? Object.entries(rawNodes as Record<string, Record<string, unknown>>)
      : [];
    const normalizeCoordinate = (value: unknown): number => {
      if (typeof value !== 'number' || !Number.isFinite(value)) return 0;
      return Math.abs(value) > 5 ? value / 150 : value;
    };
    const normalizedNodes = entries.map(([id, node]) => ({
      ...node,
      id,
      x: normalizeCoordinate(node.x),
      y: normalizeCoordinate(node.y),
      z: normalizeCoordinate(node.z),
      cluster_id: typeof node.cluster_id === 'number' ? node.cluster_id : 1,
      label: typeof node.label === 'string' ? node.label : undefined,
      kind: typeof node.kind === 'string' ? node.kind : undefined,
      file_path: typeof node.file_path === 'string' ? node.file_path : undefined,
      start_line: typeof node.start_line === 'number' ? node.start_line : undefined,
      end_line: typeof node.end_line === 'number' ? node.end_line : undefined,
      status: typeof node.status === 'string' ? node.status : undefined,
      caller_count: typeof node.caller_count === 'number' ? node.caller_count : undefined,
      callee_count: typeof node.callee_count === 'number' ? node.callee_count : undefined,
    })) as UniverseNode[];
    const edges = Array.isArray(raw.edges)
      ? raw.edges.filter((edge: unknown) => {
          if (!edge || typeof edge !== 'object') return false;
          const record = edge as Record<string, unknown>;
          return typeof record.source === 'string' && typeof record.target === 'string';
        }) as UniverseEdge[]
      : [];
    return {
      repo_id: typeof raw.repo_id === 'string' ? raw.repo_id : '',
      snapshot_id: typeof raw.snapshot_id === 'string' ? raw.snapshot_id : undefined,
      dimensions: raw.dimensions === '2D' ? '2D' : dim,
      coverage_state: typeof raw.coverage_state === 'string' ? raw.coverage_state : 'unknown',
      node_count: normalizedNodes.length,
      edge_count: edges.length,
      total_node_count: typeof raw.total_node_count === 'number' ? raw.total_node_count : normalizedNodes.length,
      total_edge_count: typeof raw.total_edge_count === 'number' ? raw.total_edge_count : edges.length,
      is_truncated: raw.is_truncated === true,
      nodes: normalizedNodes,
      edges,
    };
  }

  public async getEgoNetwork(symbolId: string): Promise<EgoNetwork> {
    const raw = await this.fetchWithTimeout<EgoNetwork & { error?: string; error_code?: string }>(
      `/api/v1/graph/ego/${encodeURIComponent(symbolId)}`
    );
    if (raw.error_code || raw.error) throw new Error(String(raw.error || raw.error_code));
    return {
      ...raw,
      incoming_callers: Array.isArray(raw.incoming_callers) ? raw.incoming_callers : [],
      outgoing_callees: Array.isArray(raw.outgoing_callees) ? raw.outgoing_callees : [],
      coverage_state: raw.coverage_state || raw.target_node?.coverage_state || 'unknown',
    };
  }

  public async readSourceFile(filePath: string, repoId?: string): Promise<SourceFileResponse> {
    const normalized = normalizeCrossPlatformPath(filePath).replace(/^\/+/, '');
    const query = new URLSearchParams({ path: normalized });
    if (repoId) query.set('repo_id', repoId);
    const response = await this.fetchWithTimeout<SourceFileResponse & { error?: string; error_code?: string }>(
      `/api/v1/files/content?${query.toString()}`
    );
    if (response.error_code || response.error) {
      throw new Error(String(response.error || response.error_code));
    }
    return response;
  }

  public async simulateEdit(
    filePath: string,
    unsavedBuffer: string,
    repoId?: string,
    budgetMs?: number
  ): Promise<SimulateEditResponse> {
    const budgetQuery =
      budgetMs !== undefined && Number.isFinite(budgetMs) && budgetMs > 0
        ? `?budget_ms=${budgetMs}`
        : '';
    const response = await this.fetchWithTimeout<SimulateEditResponse & { error?: string; error_code?: string }>(
      `/api/v1/simulate/edit${budgetQuery}`,
      {
        method: 'POST',
        body: JSON.stringify({
          file_path: filePath,
          unsaved_buffer: unsavedBuffer,
          repo_id: repoId,
        }),
      },
      SynevidApiClient.SIMULATION_TIMEOUT_MS,
    );
    if (response.error_code || response.error) {
      throw new Error(String(response.error || response.error_code));
    }
    return response;
  }

  public async getInvariants() {
    try {
      return await this.fetchWithTimeout<{ findings: InvariantFinding[] }>('/api/verify');
    } catch (error: unknown) {
      return {
        findings: [],
        verdict: 'UNAVAILABLE',
        coverage_state: 'unavailable',
        error: error instanceof Error ? error.message : 'Verification is unavailable because the daemon request failed.',
      };
    }
  }

  public async getTrajectory() {
    try {
      return await this.fetchWithTimeout<{ runs: TrajectoryRun[] }>('/api/trajectory');
    } catch (error: unknown) {
      return {
        runs: [],
        verdict: 'UNAVAILABLE',
        coverage_state: 'unavailable',
        error: error instanceof Error ? error.message : 'Trajectory is unavailable because the daemon request failed.',
      };
    }
  }

  public async getGitGalaxy(limit = 200): Promise<GitGalaxy> {
    try {
      return await this.fetchWithTimeout<GitGalaxy>(`/api/v1/git/galaxy?limit=${limit}`);
    } catch (error: unknown) {
      return {
        repo_id: '',
        head_oid: null,
        active_branch: null,
        total_commits: 0,
        commits: [],
        branches: [],
        tags: [],
        error: error instanceof Error ? error.message : 'Git history is unavailable because the daemon request failed.',
      };
    }
  }

  public async getTimeTravelFrame(oid: string, dim: '2d' | '3d' = '3d'): Promise<TimeTravelVisualFrame> {
    try {
      return await this.fetchWithTimeout<TimeTravelVisualFrame>(`/api/v1/git/time-travel/${encodeURIComponent(oid)}?dim=${dim}`);
    } catch (error: unknown) {
      return {
        oid,
        short_oid: oid.slice(0, 7),
        summary: 'Historical commit frame unavailable',
        timestamp: 0,
        dimensions: dim === '3d' ? '3D' : '2D',
        node_count: 0,
        edge_count: 0,
        nodes: [],
        edges: [],
        added_files: [],
        modified_files: [],
        deleted_files: [],
        coverage_state: 'unavailable',
        result_digest: '',
        error: error instanceof Error ? error.message : 'Historical frame is unavailable because the daemon request failed.',
      };
    }
  }

  public async getGitDiff(baseOid: string, headOid: string): Promise<SemanticDiffReport> {
    return await this.fetchWithTimeout<SemanticDiffReport>(`/api/v1/git/diff/${encodeURIComponent(baseOid)}/${encodeURIComponent(headOid)}`);
  }

  public async getGitBlame(path: string, oid = 'HEAD'): Promise<BlameReport> {
    return await this.fetchWithTimeout<BlameReport>(
      `/api/v1/git/blame?path=${encodeURIComponent(path)}&oid=${encodeURIComponent(oid)}`
    );
  }

  public async stageGit(paths: string[]): Promise<GitMutationResult> {
    return await this.fetchWithTimeout<GitMutationResult>('/api/v1/git/stage', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ paths }),
    });
  }

  public async commitGit(message: string, authorName?: string, authorEmail?: string): Promise<GitMutationResult> {
    return await this.fetchWithTimeout<GitMutationResult>('/api/v1/git/commit', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ message, author_name: authorName, author_email: authorEmail }),
    });
  }

  public async branchGit(branchName: string, action: 'create' | 'switch' | 'delete'): Promise<GitMutationResult> {
    return await this.fetchWithTimeout<GitMutationResult>('/api/v1/git/branch', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ branch_name: branchName, action }),
    });
  }

  public async undoGit(): Promise<GitMutationResult> {
    return await this.fetchWithTimeout<GitMutationResult>('/api/v1/git/undo', {
      method: 'POST',
    });
  }

  public async getGitStatus(): Promise<GitStatusReport> {
    return await this.fetchWithTimeout<GitStatusReport>('/api/v1/git/status');
  }

  public async getFileDiff(path: string): Promise<FileDiffReport> {
    return await this.fetchWithTimeout<FileDiffReport>(`/api/v1/git/diff-file?path=${encodeURIComponent(path)}`);
  }

  public async unstageGit(paths?: string[]): Promise<GitMutationResult> {
    return await this.fetchWithTimeout<GitMutationResult>('/api/v1/git/unstage', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(paths ? { paths } : {}),
    });
  }

  public async tagGit(req: TagRequest): Promise<GitMutationResult> {
    return await this.fetchWithTimeout<GitMutationResult>('/api/v1/git/tag', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(req),
    });
  }

  public async mergeGit(req: MergeRequest): Promise<GitMutationResult> {
    return await this.fetchWithTimeout<GitMutationResult>('/api/v1/git/merge', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(req),
    });
  }

  public async checkoutGit(req: CheckoutRequest): Promise<GitMutationResult> {
    return await this.fetchWithTimeout<GitMutationResult>('/api/v1/git/checkout', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(req),
    });
  }

  public async revertGit(commitOid: string): Promise<GitMutationResult> {
    return await this.fetchWithTimeout<GitMutationResult>('/api/v1/git/revert', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ commit_oid: commitOid }),
    });
  }

  public async bisectGit(req: BisectRequest): Promise<BisectReport> {
    return await this.fetchWithTimeout<BisectReport>('/api/v1/git/bisect', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify(req),
    });
  }

  public async execTerminal(command: string): Promise<TerminalExecResponse> {
    return await this.fetchWithTimeout<TerminalExecResponse>('/api/v1/terminal/exec', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ command }),
    });
  }

  public async listForensicSessions(): Promise<ForensicSession[]> {
    const response = await this.fetchWithTimeout<ForensicSessionsResponse>('/api/v1/forensics/sessions');
    if (!Array.isArray(response.sessions)) {
      throw new TypeError('Invalid forensic sessions response: expected a sessions array');
    }
    return response.sessions;
  }

  public async startForensicSession(actorName: string = 'Claude-Code', actorKind: string = 'AI_AGENT'): Promise<{ session_id: string; status: string }> {
    return await this.fetchWithTimeout<{ session_id: string; status: string }>('/api/v1/forensics/sessions/start', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ actor_name: actorName, actor_kind: actorKind }),
    });
  }

  public async getForensicTimeline(sessionId?: string): Promise<TimelineResponse> {
    const q = sessionId ? `?session_id=${encodeURIComponent(sessionId)}` : '';
    return await this.fetchWithTimeout<TimelineResponse>(`/api/v1/forensics/timeline${q}`);
  }

  public async revertForensicStep(sessionId: string, eventSeq: number): Promise<GitMutationResult> {
    return await this.fetchWithTimeout<GitMutationResult>('/api/v1/forensics/revert', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ session_id: sessionId, event_seq: eventSeq }),
    });
  }

  public async exportForensicTrace(sessionId: string): Promise<any> {
    return await this.fetchWithTimeout<any>(`/api/v1/forensics/export?session_id=${encodeURIComponent(sessionId)}`);
  }

  public async importForensicTrace(bundle: any): Promise<any> {
    return await this.fetchWithTimeout<any>('/api/v1/forensics/import', {
      method: 'POST',
      headers: { 'Content-Type': 'application/json' },
      body: JSON.stringify({ bundle }),
    });
  }

  public async getAiLedger(sessionId: string): Promise<AiSessionLedger> {
    const response = await this.fetchWithTimeout<{ ledger: AiSessionLedger }>(
      `/api/v1/ai/ledger?session_id=${encodeURIComponent(sessionId)}`,
    );
    return response.ledger;
  }

  public async queryAiCache(request: {
    session_id: string;
    symbol: string;
    query_kind: string;
    snapshot_id?: string;
    cache_mode?: string;
  }): Promise<Record<string, any>> {
    return await this.fetchWithTimeout<Record<string, any>>('/api/v1/ai/cache/query', {
      method: 'POST',
      body: JSON.stringify(request),
    });
  }

  public async getAiConfigSnippet(client: string): Promise<AiConfigSnippetResponse> {
    return await this.fetchWithTimeout<AiConfigSnippetResponse>(`/api/v1/ai/config-snippet?client=${encodeURIComponent(client)}`);
  }

  public async getAnalyticsReport(format: AnalyticsReportFormat = 'json'): Promise<AnalyticsReportEnvelope> {
    return await this.fetchWithTimeout<AnalyticsReportEnvelope>(
      `/api/v1/analytics/report?format=${encodeURIComponent(format)}`,
      undefined,
      30_000,
    );
  }

  public async getAnalyticsReportReceipt(reportId: string): Promise<AnalyticsReportReceipt> {
    const result = await this.fetchWithTimeout<AnalyticsReportReceipt & { error_code?: string; error?: string }>(
      `/api/v1/analytics/report-history/${encodeURIComponent(reportId)}`,
      undefined,
      30_000,
    );
    if (result.error_code) throw new Error(result.error || `Analytics receipt failed: ${result.error_code}`);
    if (result.report_id !== reportId || !result.evidence_digest || !result.report) {
      throw new Error('Analytics receipt response is incomplete or does not match the requested report');
    }
    return result;
  }

  public async getAnalyticsReportHistory(limit = 50): Promise<AnalyticsReportHistoryEntry[]> {
    const result = await this.fetchWithTimeout<{ reports?: AnalyticsReportHistoryEntry[]; error_code?: string; error?: string }>(
      `/api/v1/analytics/report-history?limit=${encodeURIComponent(String(limit))}`,
      undefined,
      30_000,
    );
    if (result.error_code) throw new Error(result.error || `Analytics report history failed: ${result.error_code}`);
    if (!Array.isArray(result.reports)) throw new Error('Analytics report history response is missing its reports list');
    return result.reports;
  }

  public async getLiveEventsSince(sinceSeq: number): Promise<DaemonLiveEvent[]> {
    const response = await this.fetchWithTimeout<{ events: Array<Record<string, unknown>> }>(
      `/api/v1/live/poll?since_seq=${encodeURIComponent(String(sinceSeq))}`
    );
    return (response.events || []).map((event) => this.normalizeLiveEvent(event));
  }

  private normalizeLiveEvent(raw: Record<string, unknown>): DaemonLiveEvent {
    const payload = (raw.payload || raw.data || {}) as Record<string, unknown>;
    return {
      seq_id: Number(raw.seq_id || 0),
      event_type: String(raw.event_type || raw.event || 'daemon.event'),
      timestamp_epoch_ms: Number(raw.timestamp_epoch_ms || Date.now()),
      repo_id: String(raw.repo_id || payload.repo_id || ''),
      payload,
      event: typeof raw.event === 'string' ? raw.event : undefined,
      data: typeof raw.data === 'object' && raw.data !== null
        ? (raw.data as Record<string, unknown>)
        : undefined,
    };
  }

  public subscribeLiveEvents(
    onEvent: (event: DaemonLiveEvent) => void,
    onError?: () => void,
    initialSeq = 0
  ): () => void {
    if (typeof window === 'undefined') return () => {};

    let socket: WebSocket | null = null;
    let evtSource: EventSource | null = null;
    let heartbeat: number | null = null;
    let reconnectTimer: number | null = null;
    let cancelled = false;
    let lastSeq = initialSeq;
    let replayInFlight: Promise<void> | null = null;

    const deliver = (raw: Record<string, unknown>) => {
      const parsed = this.normalizeLiveEvent(raw);
      // SSE sends a named protocol event and a browser-default message for
      // compatibility.  Replays can also overlap a reconnect boundary.
      if (!parsed.seq_id || parsed.seq_id <= lastSeq) return;
      lastSeq = parsed.seq_id;
      onEvent(parsed);
    };

    const stopHeartbeat = () => {
      if (heartbeat !== null) {
        window.clearInterval(heartbeat);
        heartbeat = null;
      }
    };

    const scheduleReconnect = (connect: () => void) => {
      if (cancelled || reconnectTimer !== null) return;
      reconnectTimer = window.setTimeout(() => {
        reconnectTimer = null;
        connect();
      }, 250);
    };

    // SSE/WebSocket are the low-latency path. Query the daemon's durable
    // sequence log whenever a transport is opened so events emitted during a
    // process restart or a short connection gap cannot be missed. `deliver`
    // enforces the same monotonic cursor for both transports and this replay.
    const replayMissedEvents = () => {
      if (cancelled || replayInFlight) return;
      replayInFlight = this.fetchWithTimeout<{
        events?: Record<string, unknown>[];
        replay_complete?: boolean;
      }>(`/api/v1/live/poll?since_seq=${encodeURIComponent(String(lastSeq))}`)
        .then((envelope) => {
          const events = Array.isArray(envelope.events) ? envelope.events : [];
          events
            .map((event) => this.normalizeLiveEvent(event))
            .sort((left, right) => left.seq_id - right.seq_id)
            .forEach((event) => deliver({
              seq_id: event.seq_id,
              event: event.event_type,
              data: event.payload,
            }));
          if (envelope.replay_complete === false && onError) onError();
        })
        .catch(() => {
          if (!cancelled && onError) onError();
        })
        .finally(() => {
          replayInFlight = null;
        });
    };

    const connectSse = () => {
      if (cancelled) return;
      replayMissedEvents();
      try {
        const sseUrl = new URL(`${this.baseUrl}/api/v1/live`);
        sseUrl.searchParams.set('since', String(lastSeq));
        sseUrl.searchParams.set('client_id', this.clientId);
        sseUrl.searchParams.set('client_type', 'ui');
        const token = this.getLoopbackToken();
        if (token) sseUrl.searchParams.set('token', token);
        evtSource = new EventSource(sseUrl.toString());
        evtSource.onmessage = (e) => {
          try {
            deliver(JSON.parse(e.data) as Record<string, unknown>);
          } catch {
            // Ignore malformed keep-alive frames; the connection remains usable.
          }
        };
        evtSource.onerror = () => {
          if (onError) onError();
          // EventSource performs its own reconnect and sends Last-Event-ID;
          // closing here makes the explicit cursor URL authoritative as well.
          if (!cancelled) {
            evtSource?.close();
            scheduleReconnect(connectWebSocket);
          }
        };
      } catch {
        if (onError) onError();
        scheduleReconnect(connectSse);
      }
    };

    const connectWebSocket = () => {
      if (cancelled || typeof WebSocket === 'undefined') {
        connectSse();
        return;
      }
      replayMissedEvents();
      try {
        const url = new URL(`${this.baseUrl}/api/v1/live`);
        url.protocol = url.protocol === 'https:' ? 'wss:' : 'ws:';
        url.searchParams.set('since', String(lastSeq));
        url.searchParams.set('client_id', this.clientId);
        url.searchParams.set('client_type', 'ui');
        const token = this.getLoopbackToken();
        if (token) url.searchParams.set('token', token);
        socket = new WebSocket(url.toString());
        socket.onopen = () => {
          stopHeartbeat();
          // tiny_http keeps a bidirectional WebSocket without a background
          // reactor. A lightweight protocol poll lets the daemon flush events
          // created by MCP/CLI callers while preserving the single WebSocket
          // connection and its ordered sequence cursor.
          const poll = () => {
            if (socket?.readyState === WebSocket.OPEN) {
              socket.send(JSON.stringify({ event: 'live.poll', data: { since_seq: lastSeq } }));
            }
          };
          poll();
          heartbeat = window.setInterval(poll, 10);
        };
        socket.onmessage = (event) => {
          try {
            deliver(JSON.parse(String(event.data)) as Record<string, unknown>);
          } catch {
            // Ignore malformed frames; the cursor remains authoritative.
          }
        };
        socket.onerror = () => {
          if (onError) onError();
          stopHeartbeat();
          socket?.close();
          socket = null;
          if (!cancelled) scheduleReconnect(connectSse);
        };
        socket.onclose = () => {
          stopHeartbeat();
          socket = null;
          if (!cancelled) scheduleReconnect(connectWebSocket);
        };
      } catch {
        if (onError) onError();
        scheduleReconnect(connectSse);
      }
    };

    // SSE is the primary browser transport because it works consistently
    // across Electron, native browsers, and cross-origin loopback pages.
    // WebSocket remains available as the reconnect fallback and for native
    // clients that need the bidirectional live protocol.
    connectSse();

    return () => {
      cancelled = true;
      stopHeartbeat();
      if (reconnectTimer !== null) {
        window.clearTimeout(reconnectTimer);
        reconnectTimer = null;
      }
      socket?.close();
      if (evtSource) {
        evtSource.close();
      }
    };
  }
}

export const api = new SynevidApiClient();
