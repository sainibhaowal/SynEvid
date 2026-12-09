// Phase 8: VS Code Extension Main Entry Point
// Wires all Phase 8 components together

import * as vscode from 'vscode';
import { vscodeUIStateMachine } from './states/UIStateMachine';
import { registerHoverProvider } from './hoverProvider';
import { registerCodeLensProvider } from './hoverProvider';
import { 
  registerImpactTreeView, 
  registerVerifyTreeView, 
  registerSessionTreeView,
  updateImpactTreeView,
  updateVerifyTreeView,
  updateSessionTreeView,
} from './treeViews';
import { synEvidDiagnostics, registerDiagnostics } from './diagnostics';
import type { VSCodeUIState } from './viewmodels/types';

// Daemon connection
let daemonUrl = 'http://127.0.0.1:3333';
let loopbackToken = '';
let isConnected = false;

export function activate(context: vscode.ExtensionContext): void {
  console.log('[SynEvid] Extension activating...');

  loadConfiguration();

  registerHoverProvider(context);
  registerCodeLensProvider(context);
  registerImpactTreeView(context);
  registerVerifyTreeView(context);
  registerSessionTreeView(context);
  registerDiagnostics();

  const commands = [
    vscode.commands.registerCommand('synvid.connect', connectToDaemon),
    vscode.commands.registerCommand('synvid.disconnect', disconnectFromDaemon),
    vscode.commands.registerCommand('synvid.reconnect', reconnectToDaemon),
    vscode.commands.registerCommand('synvid.reauth', reauthenticate),
    vscode.commands.registerCommand('synvid.baseline', createBaseline),
    vscode.commands.registerCommand('synvid.impact', runImpactAnalysis),
    vscode.commands.registerCommand('synvid.impactFile', (uri: vscode.Uri) => runImpactOnFile(uri)),
    vscode.commands.registerCommand('synvid.verify', runVerification),
    vscode.commands.registerCommand('synvid.verifyFile', (uri: vscode.Uri) => runVerifyOnFile(uri)),
    vscode.commands.registerCommand('synvid.openConfig', openConfig),
    vscode.commands.registerCommand('synvid.reportIssue', reportIssue),
    vscode.commands.registerCommand('synvid.retry', retryLastOperation),
    vscode.commands.registerCommand('synvid.rebaseline', createBaseline),
    vscode.commands.registerCommand('synvid.openSymbol', openSymbol),
    vscode.commands.registerCommand('synvid.openFinding', openFinding),
    vscode.commands.registerCommand('synvid.showEvidence', showEvidencePanel),
    vscode.commands.registerCommand('synvid.startSession', startSession),
    vscode.commands.registerCommand('synvid.endSession', endSession),
    vscode.commands.registerCommand('synvid.openEvidenceReceipt', openEvidenceReceipt),
  ];

  context.subscriptions.push(...commands);

  const unsubscribe = vscodeUIStateMachine.subscribe((state: VSCodeUIState) => {
    updateStatusBar(state);
    updateCommandsVisibility(state);
  });

  context.subscriptions.push({ dispose: unsubscribe });

  connectToDaemon();

  console.log('[SynEvid] Extension activated');
}

export function deactivate(): void {
  console.log('[SynEvid] Extension deactivating...');
  disconnectFromDaemon();
  synEvidDiagnostics.dispose();
}

function loadConfiguration(): void {
  const config = vscode.workspace.getConfiguration('synevid');
  daemonUrl = config.get<string>('daemonUrl') ?? 'http://127.0.0.1:3333';
  loopbackToken = config.get<string>('loopbackToken') ?? '';
  if (!loopbackToken && process.env.SYNEVID_LOOPBACK_TOKEN) {
    loopbackToken = process.env.SYNEVID_LOOPBACK_TOKEN;
  }
}

function createRepoFromStatus(status: any): any {
  return {
    id: status.repo_id,
    name: status.display_name,
    workspaceFolder: vscode.workspace.workspaceFolders?.[0]?.uri.fsPath ?? '',
    activeBranch: status.active_branch,
    headCommit: status.head_commit_oid,
    languages: status.languages ?? [],
    lastBaseline: status.latest_snapshot ? {
      id: status.latest_snapshot.snap_id,
      commitOid: status.latest_snapshot.commit_oid,
      timestamp: status.latest_snapshot.timestamp,
      filesScanned: status.latest_snapshot.files_count,
      symbolsFound: status.latest_snapshot.symbols_count,
      edgesFound: status.latest_snapshot.edges_count,
      coverage: { verified: 0, partial: 0, unknown: 0, unavailable: 0, error: 0, total: 0, percentageVerified: 0 },
      blake3Digest: status.latest_snapshot.blake3_digest,
      durationMs: 0,
    } : null,
    stats: {
      totalFiles: status.total_files ?? 0,
      totalSymbols: status.total_symbols ?? 0,
      totalEdges: status.total_edges ?? 0,
      lastAnalysisDurationMs: 0,
    },
  };
}

async function connectToDaemonInner(): Promise<{ repo: any; error?: Error }> {
  const response = await fetch(`${daemonUrl}/api/v1/health`, {
    headers: loopbackToken ? { 'Authorization': `Bearer ${loopbackToken}` } : {},
  });
  
  if (response.ok) {
    const data = await response.json() as { status?: string };
    if (data.status === 'ok') {
      const status = await fetchWithAuth(`${daemonUrl}/api/v1/status`);
      if (status) {
        const repo = createRepoFromStatus(status);
        return { repo };
      } else {
        return { repo: null as any };
      }
    } else {
      throw new Error(`Daemon health check failed: ${response.status}`);
    }
  }
  return { repo: null as any, error: new Error('Unexpected response') };
}

async function connectToDaemon(): Promise<void> {
  vscodeUIStateMachine.dispatch({ type: 'DAEMON_CONNECTING', attempt: 1, maxAttempts: 3 });
  try {
    const result = await connectToDaemonInner();
    if (result.repo) {
      vscodeUIStateMachine.dispatch({ type: 'DAEMON_CONNECTED', repo: result.repo });
      vscode.window.showInformationMessage('SynEvid: Connected to daemon');
    } else {
      // No repo available yet, but daemon is connected
      vscodeUIStateMachine.dispatch({ type: 'DAEMON_DISCONNECTED', error: 'No repository available' });
    }
  } catch (error) {
    vscodeUIStateMachine.dispatch({ 
      type: 'DAEMON_DISCONNECTED', 
      error: error instanceof Error ? error.message : 'Connection failed' 
    });
    vscode.window.showErrorMessage(`SynEvid: Failed to connect to daemon - ${error}`);
  }
}

async function fetchWithAuth(url: string): Promise<any> {
  const response = await fetch(url, {
    headers: loopbackToken ? { 'Authorization': `Bearer ${loopbackToken}` } : {},
  });
  if (!response.ok) return null;
  return response.json();
}

function disconnectFromDaemon(): void {
  isConnected = false;
  vscodeUIStateMachine.dispatch({ 
    type: 'DAEMON_DISCONNECTED', 
    error: 'Disconnected' 
  });
}

async function reconnectToDaemon(): Promise<void> {
  vscodeUIStateMachine.dispatch({ type: 'RECONNECTING', attempt: 1, maxAttempts: 3, lastError: 'Manual reconnect' });
  await connectToDaemon();
}

async function reauthenticate(): Promise<void> {
  const token = await vscode.window.showInputBox({
    prompt: 'Enter new loopback token',
    password: true,
  });
  
  if (token) {
    loopbackToken = token;
    await vscode.workspace.getConfiguration('synevid').update('loopbackToken', token, vscode.ConfigurationTarget.Global);
    await reconnectToDaemon();
  }
}

async function createBaseline(): Promise<void> {
  const state = vscodeUIStateMachine.getState();
  if (!['READY', 'STALE', 'FAILED_ANALYSIS', 'EMPTY_RESULT'].includes(state.kind)) {
    vscode.window.showWarningMessage('SynEvid: Cannot create baseline in current state');
    return;
  }

  vscodeUIStateMachine.dispatch({ type: 'SCAN_STARTED', stage: 'Creating baseline...' });

  try {
    const response = await fetch(`${daemonUrl}/api/v1/baseline`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        ...(loopbackToken ? { 'Authorization': `Bearer ${loopbackToken}` } : {}),
      },
      body: JSON.stringify({ persist: true }),
    });

    if (response.ok) {
      const result = await response.json();
      vscodeUIStateMachine.dispatch({ 
        type: 'ANALYSIS_COMPLETED', 
        coverage: 'verified' 
      });
      vscode.window.showInformationMessage('SynEvid: Baseline created successfully');
    } else {
      throw new Error(`Baseline failed: ${response.status}`);
    }
  } catch (error) {
    vscodeUIStateMachine.dispatch({ 
      type: 'ANALYSIS_FAILED', 
      error: { 
        code: 'BASELINE_FAILED', 
        message: error instanceof Error ? error.message : 'Baseline creation failed', 
        details: {}, 
        operation: 'baseline', 
        timestamp: Date.now(), 
        isRetryable: true 
      }, 
      recovery: { type: 'RETRY', label: 'Retry', description: 'Attempt baseline again', primary: true }
    });
  }
}

async function runImpactAnalysis(): Promise<void> {
  const editor = vscode.window.activeTextEditor;
  if (!editor) {
    vscode.window.showWarningMessage('SynEvid: No active editor');
    return;
  }

  const selection = editor.selection;
  const word = editor.document.getText(selection.isEmpty ? editor.document.getWordRangeAtPosition(selection.active) : selection);
  
  if (!word) {
    vscode.window.showWarningMessage('SynEvid: No symbol selected');
    return;
  }

  await runImpactOnSymbol(word, editor.document.uri.fsPath, selection.active.line + 1);
}

async function runImpactOnFile(uri: vscode.Uri): Promise<void> {
  const document = await vscode.workspace.openTextDocument(uri);
  const text = document.getText();
  const exportMatch = text.match(/export\s+(?:function|class|const)\s+(\w+)/);
  const symbol = exportMatch ? exportMatch[1] : undefined;
  
  if (symbol) {
    await runImpactOnSymbol(symbol, uri.fsPath, 1);
  } else {
    vscode.window.showWarningMessage('SynEvid: Could not find exported symbol in file');
  }
}

async function runImpactOnSymbol(symbol: string, filePath: string, line: number): Promise<void> {
  const state = vscodeUIStateMachine.getState();
  if (!['READY', 'STALE', 'PARTIAL_COVERAGE', 'UNKNOWN_BEHAVIOR'].includes(state.kind)) {
    vscode.window.showWarningMessage('SynEvid: Not ready for impact analysis');
    return;
  }

  vscodeUIStateMachine.dispatch({ type: 'SCAN_STARTED', stage: 'Running impact analysis...' });

  try {
    const response = await fetch(`${daemonUrl}/api/v1/impact`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        ...(loopbackToken ? { 'Authorization': `Bearer ${loopbackToken}` } : {}),
      },
      body: JSON.stringify({ 
        seed_symbols: [symbol], 
        detail: 'full',
        max_depth: 3,
        budget: 1000,
      }),
    });

    if (response.ok) {
      const result = await response.json() as { coverage: string; verdict: string };
      updateImpactTreeView(result);
      vscodeUIStateMachine.dispatch({ 
        type: 'ANALYSIS_COMPLETED', 
        coverage: result.coverage as 'verified' | 'partial' | 'unknown' 
      });
      vscode.window.showInformationMessage(`SynEvid: Impact analysis complete (${result.verdict})`);
    } else {
      throw new Error(`Impact failed: ${response.status}`);
    }
  } catch (error) {
    vscodeUIStateMachine.dispatch({ 
      type: 'ANALYSIS_FAILED', 
      error: { 
        code: 'IMPACT_FAILED', 
        message: error instanceof Error ? error.message : 'Impact analysis failed', 
        details: {}, 
        operation: 'impact', 
        timestamp: Date.now(), 
        isRetryable: true 
      }, 
      recovery: { type: 'RETRY', label: 'Retry', description: 'Attempt analysis again', primary: true }
    });
  }
}

async function runVerification(): Promise<void> {
  const state = vscodeUIStateMachine.getState();
  if (!['READY', 'STALE', 'PARTIAL_COVERAGE', 'UNKNOWN_BEHAVIOR'].includes(state.kind)) {
    vscode.window.showWarningMessage('SynEvid: Not ready for verification');
    return;
  }

  vscodeUIStateMachine.dispatch({ type: 'SCAN_STARTED', stage: 'Running verification...' });

  try {
    const response = await fetch(`${daemonUrl}/api/v1/verify`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        ...(loopbackToken ? { 'Authorization': `Bearer ${loopbackToken}` } : {}),
      },
      body: JSON.stringify({ strict: true }),
    });

    if (response.ok) {
      const result = await response.json() as { coverage: string; verdict: string };
      updateVerifyTreeView(result);
      synEvidDiagnostics.update({ verify: result });
      vscodeUIStateMachine.dispatch({ 
        type: 'ANALYSIS_COMPLETED', 
        coverage: result.coverage as 'verified' | 'partial' | 'unknown' 
      });
      vscode.window.showInformationMessage(`SynEvid: Verification complete (${result.verdict})`);
    } else {
      throw new Error(`Verify failed: ${response.status}`);
    }
  } catch (error) {
    vscodeUIStateMachine.dispatch({ 
      type: 'ANALYSIS_FAILED', 
      error: { 
        code: 'VERIFY_FAILED', 
        message: error instanceof Error ? error.message : 'Verification failed', 
        details: {}, 
        operation: 'verify', 
        timestamp: Date.now(), 
        isRetryable: true 
      }, 
      recovery: { type: 'RETRY', label: 'Retry', description: 'Attempt verification again', primary: true }
    });
  }
}

async function runVerifyOnFile(uri: vscode.Uri): Promise<void> {
  await runVerification();
}

function openConfig(): void {
  const configPath = vscode.workspace.workspaceFolders?.[0]?.uri.fsPath;
  if (configPath) {
    vscode.workspace.openTextDocument(vscode.Uri.file(configPath + '/autopsy.toml'))
      .then(doc => vscode.window.showTextDocument(doc));
  }
}

function reportIssue(): void {
  vscode.env.openExternal(vscode.Uri.parse('https://github.com/sainibhaowal/SynEvid/issues/new'));
}

function retryLastOperation(): void {
  vscode.window.showInformationMessage('SynEvid: Retry not yet implemented');
}

function openSymbol(filePath: string, line: number, column: number): void {
  vscode.workspace.openTextDocument(filePath).then(doc => {
    vscode.window.showTextDocument(doc).then(editor => {
      const position = new vscode.Position(line - 1, column - 1);
      editor.selection = new vscode.Selection(position, position);
      editor.revealRange(new vscode.Range(position, position));
    });
  });
}

function openFinding(ruleId: string, locations: any[]): void {
  if (locations?.length > 0) {
    openSymbol(locations[0].filePath, locations[0].line, locations[0].column);
  }
}

function showEvidencePanel(args: any): void {
  vscode.window.showInformationMessage('SynEvid: Evidence panel not yet implemented');
}

async function startSession(): Promise<void> {
  const actor = await vscode.window.showInputBox({
    prompt: 'Session actor name',
    value: 'VS Code User',
  });
  
  if (!actor) return;

  const kind = await vscode.window.showQuickPick(
    ['HUMAN', 'AI_AGENT', 'CI', 'OTHER'],
    { placeHolder: 'Session kind' }
  );
  
  if (!kind) return;

  try {
    const response = await fetch(`${daemonUrl}/api/v1/sessions`, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        ...(loopbackToken ? { 'Authorization': `Bearer ${loopbackToken}` } : {}),
      },
      body: JSON.stringify({ actor_name: actor, actor_kind: kind }),
    });

    if (response.ok) {
      const session = await response.json() as { id: string };
      updateSessionTreeView(session);
      vscode.window.showInformationMessage(`SynEvid: Session started (${session.id})`);
    }
  } catch (error) {
    vscode.window.showErrorMessage(`SynEvid: Failed to start session - ${error}`);
  }
}

async function endSession(): Promise<void> {
  vscode.window.showInformationMessage('SynEvid: End session not yet implemented');
}

function openEvidenceReceipt(receiptId: string): void {
  vscode.window.showInformationMessage(`SynEvid: Opening receipt ${receiptId}`);
}

function updateStatusBar(state: VSCodeUIState): void {
}

function updateCommandsVisibility(state: VSCodeUIState): void {
  vscode.commands.executeCommand('setContext', 'synevid:connected', 
    ['READY', 'STALE', 'PARTIAL_COVERAGE', 'UNKNOWN_BEHAVIOR'].includes(state.kind));
  vscode.commands.executeCommand('setContext', 'synevid:canAnalyze',
    ['READY', 'STALE'].includes(state.kind));
}