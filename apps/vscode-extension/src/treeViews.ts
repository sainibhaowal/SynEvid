// Phase 8: VS Code Tree Views
// Implements Impact, Verify, and Session tree views using typed view models

import * as vscode from 'vscode';
import { vscodeUIStateMachine } from './states/UIStateMachine';
import type { ImpactTreeItem, VerifyTreeItem, SessionTreeItem, VSCodeUIState } from './viewmodels/types';

// ============================================================================
// IMPACT TREE VIEW
// ============================================================================

class ImpactTreeDataProvider implements vscode.TreeDataProvider<ImpactTreeItem> {
  private _onDidChangeTreeData: vscode.EventEmitter<ImpactTreeItem | undefined | null | void> = new vscode.EventEmitter<ImpactTreeItem | undefined | null | void>();
  readonly onDidChangeTreeData: vscode.Event<ImpactTreeItem | undefined | null | void> = this._onDidChangeTreeData.event;

  private items: ImpactTreeItem[] = [];

  refresh(): void {
    this._onDidChangeTreeData.fire();
  }

  setItems(items: ImpactTreeItem[]): void {
    this.items = items;
    this.refresh();
  }

  getTreeItem(element: ImpactTreeItem): vscode.TreeItem {
    const item = new vscode.TreeItem(element.label, element.children ? vscode.TreeItemCollapsibleState.Collapsed : vscode.TreeItemCollapsibleState.None);
    item.description = element.description;
    item.tooltip = element.tooltip;
    item.iconPath = element.iconPath;
    item.contextValue = element.contextValue;
    item.command = element.command;
    return item;
  }

  getChildren(element?: ImpactTreeItem): vscode.ProviderResult<ImpactTreeItem[]> {
    if (element) {
      return element.children ?? [];
    }
    return this.items;
  }
}

export const impactTreeDataProvider = new ImpactTreeDataProvider();

export function registerImpactTreeView(context: vscode.ExtensionContext): vscode.Disposable {
  const treeView = vscode.window.createTreeView('synvidImpact', {
    treeDataProvider: impactTreeDataProvider,
    showCollapseAll: true,
  });

  // Subscribe to state changes
  const unsubscribe = vscodeUIStateMachine.subscribe((state: VSCodeUIState) => {
    if (state.kind === 'READY' || state.kind === 'PARTIAL_COVERAGE' || state.kind === 'UNKNOWN_BEHAVIOR') {
      // Tree is relevant
    } else if (state.kind === 'FAILED_ANALYSIS') {
      impactTreeDataProvider.setItems([{
        label: 'Analysis Failed',
        description: state.error.message,
        tooltip: state.error.message,
        iconPath: new vscode.ThemeIcon('error'),
        contextValue: 'synvid-error',
      }]);
    } else {
      impactTreeDataProvider.setItems([{
        label: 'No Repository',
        description: 'Connect to a repository to see impact analysis',
        iconPath: new vscode.ThemeIcon('repo'),
      }]);
    }
  });

  context.subscriptions.push(treeView, { dispose: unsubscribe });
  return treeView;
}

export function updateImpactTreeView(evidence: any): void {
  if (!evidence?.blastRadius) {
    impactTreeDataProvider.setItems([]);
    return;
  }

  const callers = evidence.blastRadius.damagedCallers ?? [];
  const deadSymbols = evidence.newlyDeadSymbols ?? [];
  const brokenImports = evidence.brokenImports ?? [];

  const items: ImpactTreeItem[] = [];

  // Damaged Callers group
  if (callers.length > 0) {
    items.push({
      label: `Damaged Callers (${callers.length})`,
      description: 'Symbols that call the changed symbol',
      iconPath: new vscode.ThemeIcon('call-outgoing'),
      contextValue: 'synvid-callers-group',
      children: callers.map((caller: any) => ({
        label: caller.qualifiedName,
        description: `${caller.filePath}:${caller.line}`,
        tooltip: `${caller.diagnostic}\nSeverity: ${caller.severity}`,
        iconPath: severityToIcon(caller.severity),
        contextValue: 'synvid-caller',
        severity: caller.severity.toLowerCase() as 'high' | 'medium' | 'low',
        command: {
          command: 'synvid.openSymbol',
          title: 'Open Symbol',
          arguments: [caller.filePath, caller.line, caller.column],
        },
        data: {
          symbolId: caller.stableId,
          filePath: caller.filePath,
          line: caller.line,
        },
      })),
    });
  }

  // Dead Symbols group
  if (deadSymbols.length > 0) {
    items.push({
      label: `Dead Symbols (${deadSymbols.length})`,
      description: 'Symbols that became unreachable',
      iconPath: new vscode.ThemeIcon('skull'),
      contextValue: 'synvid-dead-group',
      children: deadSymbols.map((sym: any) => ({
        label: sym.qualifiedName,
        description: `${sym.filePath} (${sym.kind})`,
        tooltip: `Reason: ${sym.reason}`,
        iconPath: new vscode.ThemeIcon('symbol-class'),
        contextValue: 'synvid-dead-symbol',
        data: {
          symbolId: sym.stableId,
          filePath: sym.filePath,
          line: 0,
        },
      })),
    });
  }

  // Broken Imports group
  if (brokenImports.length > 0) {
    items.push({
      label: `Broken Imports (${brokenImports.length})`,
      description: 'Import statements that no longer resolve',
      iconPath: new vscode.ThemeIcon('warning'),
      contextValue: 'synvid-imports-group',
      children: brokenImports.map((imp: any) => ({
        label: imp.importPath,
        description: `${imp.filePath}:${imp.line}`,
        tooltip: `Reason: ${imp.reason}`,
        iconPath: new vscode.ThemeIcon('import'),
        contextValue: 'synvid-broken-import',
        data: {
          symbolId: '',
          filePath: imp.filePath,
          line: imp.line,
        },
      })),
    });
  }

  if (items.length === 0) {
    items.push({
      label: 'No Impact Detected',
      description: 'The change has no propagated effects',
      iconPath: new vscode.ThemeIcon('check'),
      contextValue: 'synvid-no-impact',
    });
  }

  impactTreeDataProvider.setItems(items);
}

// ============================================================================
// VERIFY TREE VIEW
// ============================================================================

class VerifyTreeDataProvider implements vscode.TreeDataProvider<VerifyTreeItem> {
  private _onDidChangeTreeData: vscode.EventEmitter<VerifyTreeItem | undefined | null | void> = new vscode.EventEmitter<VerifyTreeItem | undefined | null | void>();
  readonly onDidChangeTreeData: vscode.Event<VerifyTreeItem | undefined | null | void> = this._onDidChangeTreeData.event;

  private items: VerifyTreeItem[] = [];

  refresh(): void {
    this._onDidChangeTreeData.fire();
  }

  setItems(items: VerifyTreeItem[]): void {
    this.items = items;
    this.refresh();
  }

  getTreeItem(element: VerifyTreeItem): vscode.TreeItem {
    const item = new vscode.TreeItem(element.label, element.children ? vscode.TreeItemCollapsibleState.Collapsed : vscode.TreeItemCollapsibleState.None);
    item.description = element.description;
    item.tooltip = element.tooltip;
    item.iconPath = element.iconPath;
    item.contextValue = element.contextValue;
    item.command = element.command;
    return item;
  }

  getChildren(element?: VerifyTreeItem): vscode.ProviderResult<VerifyTreeItem[]> {
    if (element) {
      return element.children ?? [];
    }
    return this.items;
  }
}

export const verifyTreeDataProvider = new VerifyTreeDataProvider();

export function registerVerifyTreeView(context: vscode.ExtensionContext): vscode.Disposable {
  const treeView = vscode.window.createTreeView('synvidVerify', {
    treeDataProvider: verifyTreeDataProvider,
    showCollapseAll: true,
  });

  const unsubscribe = vscodeUIStateMachine.subscribe((state: VSCodeUIState) => {
    if (state.kind === 'READY' || state.kind === 'STALE' || state.kind === 'PARTIAL_COVERAGE') {
      // Tree is relevant
    } else if (state.kind === 'FAILED_ANALYSIS') {
      verifyTreeDataProvider.setItems([{
        label: 'Verification Failed',
        description: state.error.message,
        tooltip: state.error.message,
        iconPath: new vscode.ThemeIcon('error'),
        contextValue: 'synvid-error',
      }]);
    } else {
      verifyTreeDataProvider.setItems([{
        label: 'No Repository',
        description: 'Connect to a repository to see verification results',
        iconPath: new vscode.ThemeIcon('repo'),
      }]);
    }
  });

  context.subscriptions.push(treeView, { dispose: unsubscribe });
  return treeView;
}

export function updateVerifyTreeView(evidence: any): void {
  if (!evidence?.findings) {
    verifyTreeDataProvider.setItems([]);
    return;
  }

  const findings = evidence.findings as any[];
  
  // Group by status
  const passed = findings.filter(f => f.status === 'PASS');
  const failed = findings.filter(f => f.status === 'FAIL');
  const warned = findings.filter(f => f.status === 'WARN');
  const partial = findings.filter(f => f.status === 'PARTIAL');
  const unknown = findings.filter(f => f.status === 'UNKNOWN');

  const items: VerifyTreeItem[] = [];

  if (failed.length > 0) {
    items.push({
      label: `Failed (${failed.length})`,
      description: 'Invariant violations that must be fixed',
      iconPath: new vscode.ThemeIcon('error'),
      contextValue: 'synvid-failed-group',
      children: failed.map(f => ({
        label: f.ruleName ?? f.ruleId,
        description: `${f.entities.join(', ')}`,
        tooltip: f.message,
        iconPath: new vscode.ThemeIcon('error'),
        contextValue: 'synvid-failed-rule',
        status: 'fail',
        command: {
          command: 'synvid.openFinding',
          title: 'Open Finding',
          arguments: [f.ruleId, f.locations],
        },
        data: {
          ruleId: f.ruleId,
          filePath: f.locations?.[0]?.filePath ?? '',
          line: f.locations?.[0]?.line ?? 0,
        },
      })),
    });
  }

  if (warned.length > 0) {
    items.push({
      label: `Warnings (${warned.length})`,
      description: 'Potential issues that should be reviewed',
      iconPath: new vscode.ThemeIcon('warning'),
      contextValue: 'synvid-warned-group',
      children: warned.map(f => ({
        label: f.ruleName ?? f.ruleId,
        description: `${f.entities.join(', ')}`,
        tooltip: f.message,
        iconPath: new vscode.ThemeIcon('warning'),
        contextValue: 'synvid-warned-rule',
        status: 'warn',
        data: {
          ruleId: f.ruleId,
          filePath: f.locations?.[0]?.filePath ?? '',
          line: f.locations?.[0]?.line ?? 0,
        },
      })),
    });
  }

  if (partial.length > 0) {
    items.push({
      label: `Partial Coverage (${partial.length})`,
      description: 'Rules with incomplete analysis',
      iconPath: new vscode.ThemeIcon('question'),
      contextValue: 'synvid-partial-group',
      children: partial.map(f => ({
        label: f.ruleName ?? f.ruleId,
        description: `${f.entities.join(', ')}`,
        tooltip: f.message,
        iconPath: new vscode.ThemeIcon('question'),
        contextValue: 'synvid-partial-rule',
        status: 'partial',
        data: {
          ruleId: f.ruleId,
          filePath: f.locations?.[0]?.filePath ?? '',
          line: f.locations?.[0]?.line ?? 0,
        },
      })),
    });
  }

  if (passed.length > 0) {
    items.push({
      label: `Passed (${passed.length})`,
      description: 'Invariants that are satisfied',
      iconPath: new vscode.ThemeIcon('check'),
      contextValue: 'synvid-passed-group',
      children: passed.slice(0, 20).map(f => ({
        label: f.ruleName ?? f.ruleId,
        description: '✓',
        tooltip: 'Passed',
        iconPath: new vscode.ThemeIcon('check'),
        contextValue: 'synvid-passed-rule',
        status: 'pass',
      })),
    });
  }

  if (unknown.length > 0) {
    items.push({
      label: `Unknown (${unknown.length})`,
      description: 'Rules that could not be evaluated',
      iconPath: new vscode.ThemeIcon('question'),
      contextValue: 'synvid-unknown-group',
      children: unknown.slice(0, 20).map(f => ({
        label: f.ruleName ?? f.ruleId,
        description: '?',
        tooltip: f.message,
        iconPath: new vscode.ThemeIcon('question'),
        contextValue: 'synvid-unknown-rule',
        status: 'unknown',
      })),
    });
  }

  if (items.length === 0) {
    items.push({
      label: 'No Invariants Configured',
      description: 'Add invariants to .autopsy/invariants.yml',
      iconPath: new vscode.ThemeIcon('info'),
      contextValue: 'synvid-no-invariants',
    });
  }

  verifyTreeDataProvider.setItems(items);
}

// ============================================================================
// SESSION TIMELINE TREE VIEW
// ============================================================================

class SessionTreeDataProvider implements vscode.TreeDataProvider<SessionTreeItem> {
  private _onDidChangeTreeData: vscode.EventEmitter<SessionTreeItem | undefined | null | void> = new vscode.EventEmitter<SessionTreeItem | undefined | null | void>();
  readonly onDidChangeTreeData: vscode.Event<SessionTreeItem | undefined | null | void> = this._onDidChangeTreeData.event;

  private items: SessionTreeItem[] = [];

  refresh(): void {
    this._onDidChangeTreeData.fire();
  }

  setItems(items: SessionTreeItem[]): void {
    this.items = items;
    this.refresh();
  }

  getTreeItem(element: SessionTreeItem): vscode.TreeItem {
    const item = new vscode.TreeItem(element.label, element.children ? vscode.TreeItemCollapsibleState.Collapsed : vscode.TreeItemCollapsibleState.None);
    item.description = element.description;
    item.tooltip = element.tooltip;
    item.iconPath = element.iconPath;
    item.contextValue = element.contextValue;
    item.command = element.command;
    return item;
  }

  getChildren(element?: SessionTreeItem): vscode.ProviderResult<SessionTreeItem[]> {
    if (element) {
      return element.children ?? [];
    }
    return this.items;
  }
}

export const sessionTreeDataProvider = new SessionTreeDataProvider();

export function registerSessionTreeView(context: vscode.ExtensionContext): vscode.Disposable {
  const treeView = vscode.window.createTreeView('synvidSession', {
    treeDataProvider: sessionTreeDataProvider,
    showCollapseAll: true,
  });

  context.subscriptions.push(treeView);
  return treeView;
}

export function updateSessionTreeView(session: any): void {
  if (!session) {
    sessionTreeDataProvider.setItems([{
      label: 'No Active Session',
      description: 'Start a session with "SynEvid: Start Session"',
      iconPath: new vscode.ThemeIcon('clock'),
    }]);
    return;
  }

  const items: SessionTreeItem[] = [{
    label: `Session: ${session.id}`,
    description: `${session.actorName} (${session.kind})`,
    tooltip: `Status: ${session.status}\nBaseline: ${session.baselineId}\nEvents: ${session.eventsCount}\nFiles Touched: ${session.filesTouched}`,
    iconPath: new vscode.ThemeIcon('history'),
    contextValue: 'synvid-session',
    children: [
      {
        label: 'Workflows',
        description: `${session.workflows?.length ?? 0} workflows`,
        iconPath: new vscode.ThemeIcon('workflow'),
        children: session.workflows?.map((w: any) => ({
          label: w.name,
          description: `${w.type} - ${w.status}`,
          tooltip: `Type: ${w.type}\nStatus: ${w.status}\nEvents: ${w.startEventSeq}-${w.endEventSeq ?? 'ongoing'}`,
          iconPath: new vscode.ThemeIcon('play'),
          contextValue: 'synvid-workflow',
          data: {
            sessionId: session.id,
            workflowId: w.workflowId,
          },
        })) ?? [],
      },
    ],
  }];

  sessionTreeDataProvider.setItems(items);
}

// ============================================================================
// HELPERS
// ============================================================================

function severityToIcon(severity: string): vscode.ThemeIcon {
  switch (severity) {
    case 'HIGH': return new vscode.ThemeIcon('error', new vscode.ThemeColor('errorForeground'));
    case 'MEDIUM': return new vscode.ThemeIcon('warning', new vscode.ThemeColor('editorWarning.foreground'));
    default: return new vscode.ThemeIcon('info', new vscode.ThemeColor('editorInfo.foreground'));
  }
}