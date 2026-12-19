#!/usr/bin/env node
import { StdioServerTransport } from '@modelcontextprotocol/server/stdio';
import { createAutopsyMcpServer } from './server.js';

let mcpRequestSeq = 0;

function emitLog(
  severity: 'info' | 'error',
  status: string,
  errorCode: string | null,
  message: string,
): void {
  mcpRequestSeq += 1;
  const record = {
    timestamp: new Date().toISOString(),
    severity,
    class: 'lifecycle',
    component: 'mcp-server',
    component_version: '0.7.3',
    operation_id: `mcp:${status.toLowerCase()}`,
    request_id: `req-mcp-server-${mcpRequestSeq}`,
    client_id: 'mcp-server',
    client_type: 'mcp',
    repository_id: null,
    snapshot_id: null,
    session_id: null,
    workflow_id: null,
    event_seq: null,
    status,
    error_code: errorCode,
    duration_ms: null,
    budget_ms: null,
    budget_exhausted: false,
    coverage_state: null,
    truncated: false,
    result_digest: null,
    message,
  };
  // Always write diagnostics to stderr; stdout is strictly JSON-RPC transport.
  process.stderr.write(`${JSON.stringify(record)}\n`);
}

// SynEvid PR forensic gate verification
async function main() {
  const server = createAutopsyMcpServer();
  const transport = new StdioServerTransport();

  // Handle process termination gracefully
  process.on('SIGINT', async () => {
    await server.close();
    process.exit(0);
  });

  process.on('SIGTERM', async () => {
    await server.close();
    process.exit(0);
  });

  await server.connect(transport);
  emitLog('info', 'OK', null, 'Server running on stdio transport');
}

main().catch((error) => {
  const msg = error instanceof Error ? error.message : String(error);
  emitLog('error', 'ERROR', 'ERR-MCP-FATAL', `Fatal error: ${msg}`);
  process.exit(1);
});
