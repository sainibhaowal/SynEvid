# MCP Server Endpoints

Model Context Protocol server endpoints for SynEvid integration.

---

## Overview

The MCP server exposes SynEvid functionality via the Model Context Protocol for AI agent integration.

---

## Server Configuration

```bash
cd apps/mcp-server
npm ci
npm run build
npm start
```

Default: `stdio` transport, loopback authentication.

---

## Tools

### `autopsy_baseline`
Create a baseline snapshot.

```json
{
  "name": "autopsy_baseline",
  "arguments": {
    "repository": "/path/to/repo",
    "revision": "HEAD",
    "incremental": false,
    "baseline_id": "optional-snapshot-id"
  }
}
```

**Returns:** `EvidenceEnvelope` with baseline result.

---

### `autopsy_verify`
Evaluate invariants.

```json
{
  "name": "autopsy_verify",
  "arguments": {
    "repository": "/path/to/repo",
    "strict": false,
    "invariants_file": ".autopsy/invariants.yml",
    "baseline_id": "optional-snapshot-id"
  }
}
```

**Returns:** `EvidenceEnvelope` with verification result.

---

### `autopsy_impact`
Compute blast radius.

```json
{
  "name": "autopsy_impact",
  "arguments": {
    "repository": "/path/to/repo",
    "symbol": ["calculateTotal", "UserService.getUser"],
    "direction": "bidirectional",
    "max_depth": 10,
    "budget": 1000,
    "snapshot_id": "optional-snapshot-id",
    "edge_kinds": "calls,imports,references",
    "profile": "full",
    "top_k": 10,
    "detail": "full"
  }
}
```

**Returns:** `EvidenceEnvelope` with blast radius.

---

### `autopsy_diff`
Compare snapshots.

```json
{
  "name": "autopsy_diff",
  "arguments": {
    "before": "snapshot-id",
    "after": "optional-snapshot-id"
  }
}
```

---

### `autopsy_symbols`
List symbols with pagination.

```json
{
  "name": "autopsy_symbols",
  "arguments": {
    "repository": "/path/to/repo",
    "limit": 50,
    "offset": 0,
    "kind": "function",
    "snapshot_id": "optional"
  }
}
```

---

### `autopsy_find`
Search symbols.

```json
{
  "name": "autopsy_find",
  "arguments": {
    "repository": "/path/to/repo",
    "pattern": "calculate",
    "kind": "function",
    "name_only": false,
    "limit": 50,
    "offset": 0
  }
}
```

---

### `autopsy_map`
Graph projection.

```json
{
  "name": "autopsy_map",
  "arguments": {
    "repository": "/path/to/repo",
    "top": 25,
    "under": "src/domain",
    "snapshot_id": "optional"
  }
}
```

---

### `autopsy_edges`
List edges for symbol.

```json
{
  "name": "autopsy_edges",
  "arguments": {
    "repository": "/path/to/repo",
    "source": "symbol-id-or-name",
    "direction": "bidirectional",
    "kind": "calls",
    "limit": 50,
    "offset": 0
  }
}
```

---

### `autopsy_session`
Session management.

```json
{
  "name": "autopsy_session",
  "arguments": {
    "action": "start",
    "repository": "/path/to/repo"
  }
}
```

| Action | Arguments |
|--------|-----------|
| `start` | `repository` |
| `record` | `session_id`, `cli_arg`, `exit_code`, `snapshot_id?`, `note?` |
| `show` | `session_id` |
| `close` | `session_id` |
| `report` | `session_id?` |
| `list` | — |

---

### `autopsy_explain`
Explain evidence for finding or symbol.

```json
{
  "name": "autopsy_explain",
  "arguments": {
    "repository": "/path/to/repo",
    "target": "finding-id-or-symbol-id"
  }
}
```

---

### `autopsy_doctor`
System diagnostics.

```json
{
  "name": "autopsy_doctor",
  "arguments": {
    "repository": "/path/to/repo"
  }
}
```

---

## Resources

### `autopsy://repository/{id}`
Repository metadata and status.

### `autopsy://snapshot/{id}`
Snapshot metadata and digest.

### `autopsy://evidence/{id}`
Evidence envelope by operation ID.

### `autopsy://session/{id}`
Session record and forensic report.

### `autopsy://invariant/{id}`
Invariant rule definition.

---

## Prompts

### `autopsy/analyze-impact`
Guided impact analysis workflow.

```json
{
  "name": "autopsy/analyze-impact",
  "arguments": {
    "repository": "/path/to/repo",
    "symbol": "UserService.getUser"
  }
}
```

### `autopsy/verify-invariants`
Guided invariant verification.

```json
{
  "name": "autopsy/verify-invariants",
  "arguments": {
    "repository": "/path/to/repo",
    "strict": true
  }
}
```

### `autopsy/investigate-finding`
Forensic investigation workflow.

```json
{
  "name": "autopsy/investigate-finding",
  "arguments": {
    "repository": "/path/to/repo",
    "finding_id": "finding-123"
  }
}
```

---

## Authentication

All requests require loopback authentication:

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "method": "tools/call",
  "params": {
    "name": "autopsy_verify",
    "arguments": { ... }
  }
}
```

Headers:
```
Authorization: Bearer <loopback_token>
```

Token provided by daemon on startup (printed to stderr).

---

## Error Responses

```json
{
  "jsonrpc": "2.0",
  "id": 1,
  "error": {
    "code": -32600,
    "message": "Invalid arguments",
    "data": {
      "what_failed": "argument_parse",
      "why": "missing required field: repository",
      "next_action": "provide repository path"
    }
  }
}
```

---

## Transport

- **Default**: stdio (subprocess)
- **Alternative**: HTTP+SSE via `--transport http`

```bash
# stdio (default)
npm start

# HTTP
npm start -- --transport http --port 3334
```

---

## Authentication

- Loopback token generated at startup
- Printed to stderr on startup
- Passed via `Authorization: Bearer <token>` header
- Token rotates on daemon restart