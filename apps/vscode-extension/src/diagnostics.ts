// Phase 8: VS Code Diagnostics Provider
// Shows SynEvid findings in the Problems panel using DiagnosticViewModel

import * as vscode from 'vscode';
import { vscodeUIStateMachine } from './states/UIStateMachine';
import { mapSeverityToVSCode, mapVerifySeverityToVSCode } from './viewmodels/types';
import type { DiagnosticViewModel, VerifyFindingViewModel, DamagedCallerViewModel } from './viewmodels/types';

export class SynEvidDiagnosticCollection {
  private diagnosticCollection: vscode.DiagnosticCollection;
  private currentDiagnostics: Map<string, vscode.Diagnostic[]> = new Map();

  constructor() {
    this.diagnosticCollection = vscode.languages.createDiagnosticCollection('synevid');
  }

  dispose(): void {
    this.diagnosticCollection.dispose();
  }

  // Update diagnostics from impact evidence
  updateFromImpact(evidence: any): void {
    this.clear();

    if (!evidence?.blastRadius?.damagedCallers) return;

    const callers = evidence.blastRadius.damagedCallers as DamagedCallerViewModel[];
    
    for (const caller of callers) {
      const uri = vscode.Uri.file(caller.filePath);
      const range = new vscode.Range(
        caller.line - 1, caller.column - 1,
        caller.line - 1, caller.column
      );

      const diagnostic = new vscode.Diagnostic(
        range,
        `[SynEvid Impact] ${caller.diagnostic}`,
        mapSeverityToVSCode(caller.severity)
      );

      diagnostic.source = 'synvid-impact';
      diagnostic.code = 'DAMAGED_CALLER';
      diagnostic.relatedInformation = [
        new vscode.DiagnosticRelatedInformation(
          new vscode.Location(uri, range),
          `Called by ${caller.qualifiedName}`
        ),
      ];

      this.addDiagnostic(uri, diagnostic);
    }

    // Also add dead symbols
    if (evidence.newlyDeadSymbols) {
      for (const dead of evidence.newlyDeadSymbols as any[]) {
        const uri = vscode.Uri.file(dead.filePath);
        const range = new vscode.Range(0, 0, 0, 0); // File-level

        const diagnostic = new vscode.Diagnostic(
          range,
          `[SynEvid Impact] Dead symbol: ${dead.qualifiedName} (${dead.kind}) - ${dead.reason}`,
          vscode.DiagnosticSeverity.Error
        );

        diagnostic.source = 'synvid-impact';
        diagnostic.code = 'DEAD_SYMBOL';

        this.addDiagnostic(uri, diagnostic);
      }
    }

    // Broken imports
    if (evidence.brokenImports) {
      for (const imp of evidence.brokenImports as any[]) {
        const uri = vscode.Uri.file(imp.filePath);
        const range = new vscode.Range(
          imp.line - 1, 0,
          imp.line - 1, 100
        );

        const diagnostic = new vscode.Diagnostic(
          range,
          `[SynEvid Impact] Broken import: ${imp.importPath} - ${imp.reason}`,
          vscode.DiagnosticSeverity.Error
        );

        diagnostic.source = 'synvid-impact';
        diagnostic.code = 'BROKEN_IMPORT';

        this.addDiagnostic(uri, diagnostic);
      }
    }

    // Syntax errors
    if (evidence.syntaxErrors) {
      for (const err of evidence.syntaxErrors as any[]) {
        const uri = vscode.Uri.file(err.filePath);
        const range = new vscode.Range(
          err.line - 1, err.column - 1,
          err.line - 1, err.column + 10
        );

        const diagnostic = new vscode.Diagnostic(
          range,
          `[SynEvid Impact] Syntax error: ${err.message}`,
          vscode.DiagnosticSeverity.Error
        );

        diagnostic.source = 'synvid-impact';
        diagnostic.code = 'SYNTAX_ERROR';

        this.addDiagnostic(uri, diagnostic);
      }
    }
  }

  // Update diagnostics from verify evidence
  updateFromVerify(evidence: any): void {
    this.clear();

    if (!evidence?.findings) return;

    for (const finding of evidence.findings as VerifyFindingViewModel[]) {
      if (finding.status === 'PASS') continue; // Don't show passing as diagnostics

      for (const location of finding.locations ?? []) {
        const uri = vscode.Uri.file(location.filePath);
        const range = new vscode.Range(
          location.line - 1, location.column - 1,
          location.line - 1, location.column - 1 + (location.length || 1)
        );

        const severity = mapVerifySeverityToVSCode(finding.severity);
        
        const diagnostic = new vscode.Diagnostic(
          range,
          `[SynEvid Verify] ${finding.ruleName}: ${finding.message}`,
          severity
        );

        diagnostic.source = 'synvid-verify';
        diagnostic.code = finding.ruleId;
        diagnostic.relatedInformation = (finding.entities ?? []).map((entity: string) => 
          new vscode.DiagnosticRelatedInformation(
            new vscode.Location(uri, range),
            `Entity: ${entity}`
          )
        );

        this.addDiagnostic(uri, diagnostic);
      }
    }
  }

  // Update from both impact and verify
  update(evidence: { impact?: any; verify?: any }): void {
    this.clear();

    if (evidence.impact) this.updateFromImpact(evidence.impact);
    if (evidence.verify) this.updateFromVerify(evidence.verify);
  }

  private addDiagnostic(uri: vscode.Uri, diagnostic: vscode.Diagnostic): void {
    const existing = this.currentDiagnostics.get(uri.fsPath) ?? [];
    existing.push(diagnostic);
    this.currentDiagnostics.set(uri.fsPath, existing);
    this.diagnosticCollection.set(uri, existing);
  }

  public clear(): void {
    this.diagnosticCollection.clear();
    this.currentDiagnostics.clear();
  }
}

// Singleton instance
export const synEvidDiagnostics = new SynEvidDiagnosticCollection();

// Register with state machine
export function registerDiagnostics(): void {
  vscodeUIStateMachine.subscribe((state) => {
    if (state.kind === 'FAILED_ANALYSIS' || state.kind === 'UNAVAILABLE_DAEMON') {
      synEvidDiagnostics.clear();
    }
  });
}