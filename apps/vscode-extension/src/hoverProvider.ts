// Phase 8: VS Code Hover Provider
// Uses HoverViewModel to show impact/verify info on symbol hover

import * as vscode from 'vscode';
import { vscodeUIStateMachine } from './states/UIStateMachine';
import { createVSCodeRecoveryAction, mapSeverityToVSCode } from './viewmodels/types';
import type { HoverViewModel, VSCodeRecoveryAction } from './viewmodels/types';

// In a real implementation, this would call the daemon API
// For now, we'll simulate the API calls
async function fetchHoverData(symbol: string, filePath: string, line: number): Promise<HoverViewModel | null> {
  try {
    // This would call the daemon's impact/verify APIs
    // const impact = await fetch(`${daemonUrl}/api/v1/impact`, ...);
    // const verify = await fetch(`${daemonUrl}/api/v1/verify`, ...);
    
    // Mock implementation for now
    return {
      symbol,
      filePath,
      line,
      verdict: 'PASS',
      coverage: 'verified',
      impactSummary: `No damaged callers found for ${symbol}`,
      verifySummary: 'All invariants pass',
      damagedCallersCount: 0,
      failedRulesCount: 0,
      recoveryActions: [],
      evidenceUri: `command:synvid.showEvidence?${encodeURIComponent(JSON.stringify({ symbol, filePath, line }))}`,
    };
  } catch (error) {
    console.error('Failed to fetch hover data:', error);
    return null;
  }
}

export function registerHoverProvider(context: vscode.ExtensionContext): vscode.Disposable {
  const provider = vscode.languages.registerHoverProvider(
    [
      { scheme: 'file', language: 'typescript' },
      { scheme: 'file', language: 'javascript' },
      { scheme: 'file', language: 'python' },
      { scheme: 'file', language: 'rust' },
      { scheme: 'file', language: 'go' },
      { scheme: 'file', language: 'java' },
      { scheme: 'file', language: 'csharp' },
    ],
    {
      async provideHover(document, position) {
        const state = vscodeUIStateMachine.getState();
        
        // Only show hover if we have a repository ready
        if (!['READY', 'STALE', 'PARTIAL_COVERAGE', 'UNKNOWN_BEHAVIOR'].includes(state.kind)) {
          return null;
        }

        // Get symbol at position
        const wordRange = document.getWordRangeAtPosition(position);
        if (!wordRange) return null;

        const symbol = document.getText(wordRange);
        if (!symbol || symbol.length < 2) return null;

        const filePath = document.uri.fsPath;
        const line = position.line + 1;

        // Fetch hover data
        const hoverData = await fetchHoverData(symbol, filePath, line);
        if (!hoverData) return null;

        // Build markdown hover content
        const markdown = new vscode.MarkdownString();
        markdown.isTrusted = true;
        markdown.supportHtml = true;

        // Header with verdict badges
        markdown.appendMarkdown(`## ${hoverData.symbol}\n\n`);
        
        // Impact section
        markdown.appendMarkdown(`### Impact Analysis\n`);
        markdown.appendMarkdown(`- **Verdict**: ${hoverData.verdict}\n`);
        markdown.appendMarkdown(`- **Coverage**: ${hoverData.coverage}\n`);
        markdown.appendMarkdown(`- **Damaged Callers**: ${hoverData.damagedCallersCount}\n`);
        markdown.appendMarkdown(`- **Summary**: ${hoverData.impactSummary}\n\n`);

        // Verification section
        markdown.appendMarkdown(`### Verification\n`);
        markdown.appendMarkdown(`- **Verdict**: ${hoverData.verdict}\n`);
        markdown.appendMarkdown(`- **Coverage**: ${hoverData.coverage}\n`);
        markdown.appendMarkdown(`- **Failed Rules**: ${hoverData.failedRulesCount}\n`);
        markdown.appendMarkdown(`- **Summary**: ${hoverData.verifySummary}\n\n`);

        // Recovery actions
        if (hoverData.recoveryActions.length > 0) {
          markdown.appendMarkdown(`### Recovery Actions\n`);
          for (const action of hoverData.recoveryActions) {
            markdown.appendMarkdown(`- **${action.label}**: ${action.description}\n`);
          }
        }

        // Link to full evidence
        if (hoverData.evidenceUri) {
          markdown.appendMarkdown(`\n[View Full Evidence](${hoverData.evidenceUri})\n`);
        }

        return new vscode.Hover(markdown, wordRange);
      }
    }
  );

  context.subscriptions.push(provider);
  return provider;
}

// Also register a CodeLens provider for showing evidence inline
export function registerCodeLensProvider(context: vscode.ExtensionContext): vscode.Disposable {
  const provider = vscode.languages.registerCodeLensProvider(
    [
      { scheme: 'file', language: 'typescript' },
      { scheme: 'file', language: 'javascript' },
      { scheme: 'file', language: 'python' },
      { scheme: 'file', language: 'rust' },
      { scheme: 'file', language: 'go' },
      { scheme: 'file', language: 'java' },
      { scheme: 'file', language: 'csharp' },
    ],
    {
      async provideCodeLenses(document) {
        const state = vscodeUIStateMachine.getState();
        
        if (!['READY', 'STALE', 'PARTIAL_COVERAGE', 'UNKNOWN_BEHAVIOR'].includes(state.kind)) {
          return [];
        }

        const lenses: vscode.CodeLens[] = [];
        
        // Add a CodeLens at the top of the file
        const range = new vscode.Range(0, 0, 0, 0);
        lenses.push(new vscode.CodeLens(range, {
          title: '$(graph) SynEvid: Analyze File Impact',
          command: 'synvid.impactFile',
          arguments: [document.uri],
        }));

        lenses.push(new vscode.CodeLens(range, {
          title: '$(checklist) SynEvid: Verify File',
          command: 'synvid.verifyFile',
          arguments: [document.uri],
        }));

        return lenses;
      }
    }
  );

  context.subscriptions.push(provider);
  return provider;
}