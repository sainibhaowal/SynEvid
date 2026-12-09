# CLI Reference

Complete command-line interface reference for the SynEvid CLI (`autopsy`).

---

## Global Options

| Flag | Short | Type | Default | Description |
|------|-------|------|---------|-------------|
| `--repo-root` | `-r` | Path | `.` | Target repository root directory |
| `--format` | `-f` | Enum | `text` | Output format: `text`, `json`, `sarif` |
| `--db-path` | | Path | `.autopsy/storage.db` | SQLite database path |
| `--cache-dir` | | Path | `.autopsy/cache` | Content-addressed cache directory |
| `--wal` | | Bool | `false` | Enable SQLite WAL mode |
| `--persist` | | Bool | `false` | Persist analysis results to storage |
| `--offline` | | Bool | `false` | Run without daemon (offline mode) |
| `--daemon-host` | | String | `127.0.0.1` | Daemon host address |
| `--daemon-port` | | u16 | `3333` | Daemon port |
| `--suggestion` | | String | — | Correction receipt text |
| `--disable-suggestion` | | Bool | `false` | Disable suggestion storage |
| `--help` | `-h` | — | — | Print help |
| `--version` | `-V` | — | — | Print version |

---

## Exit Codes

| Code | Constant | Meaning |
|------|----------|---------|
| 0 | `EXIT_PASS` | All checks passed |
| 2 | `EXIT_POLICY_FAIL` | Invariant/contract violations |
| 3 | `EXIT_ANALYSIS_ERROR` | Config, parse, or I/O failure |
| 4 | `EXIT_UNSUPPORTED` | Unsupported syntax/unknown coverage |

---

## Subcommands

### `autopsy init`
Initialize configuration files.

```bash
autopsy init [--force] [-r <repo-root>]
```

| Flag | Description |
|------|-------------|
| `--force` | Overwrite existing configs |

**Creates:**
- `autopsy.toml` — Engine configuration
- `.autopsy/invariants.yml` — Invariant rules
- `.autopsy/baseline.json` — Accepted debt (empty)

**Exit codes:** 0 (success), 3 (repo not found)

---

### `autopsy baseline`
Scan repository, compute snapshot, build dependency graph, save to storage.

```bash
autopsy baseline [--revision <rev>] [--incremental] [--baseline-id <id>] [-r <repo>] [-f <format>]
```

| Flag | Description |
|------|-------------|
| `--revision <rev>` | Git revision to analyze (default: HEAD) |
| `--incremental` | Reuse per-file artifacts for unchanged files |
| `--baseline-id <id>` | Snapshot ID for incremental reuse |

**Exit codes:** 0 (success), 2 (invariant violations), 3 (config/error), 4 (unsupported)

---

### `autopsy verify`
Evaluate invariant rules against current snapshot or diff.

```bash
autopsy verify [--strict] [--invariants-file <path>] [--baseline-id <id>] [-r <repo>] [-f <format>]
```

| Flag | Description |
|------|-------------|
| `--strict` | Exit 4 on UNKNOWN/PARTIAL coverage |
| `--invariants-file <path>` | Custom invariants YAML |
| `--baseline-id <id>` | Verify diff against baseline |

**Exit codes:** 0 (pass), 2 (fail), 3 (error), 4 (unknown/partial in strict)

---

### `autopsy impact`
Compute bounded transitive impact analysis from seed symbols.

```bash
autopsy impact --symbol <sym>... [--direction <dir>] [--max-depth <n>] [--budget <n>] [--snapshot-id <id>] [--edge-kinds <kinds>] [--profile <profile>] [--top-k <n>] [--detail <level>] [-r <repo>] [-f <format>]
```

| Flag | Description |
|------|-------------|
| `-s, --symbol <sym>` | Seed symbols (required, repeatable) |
| `--direction` | `forward`, `backward`, `bidirectional` |
| `--max-depth` | Traversal depth limit (default: 10) |
| `--budget` | Max nodes to visit (default: 1000) |
| `--snapshot-id` | Analyze stored snapshot |
| `--edge-kinds` | Comma-separated: `contains,imports,references,calls,implements,inherits,reads-schema,writes-schema,test-covers` |
| `--profile` | `full` (default) or `callers` |
| `--top-k` | Ranked shortlist size |
| `--detail` | `full` or `summary` |

**Exit codes:** 0 (success), 3 (error)

---

### `autopsy diff`
Compare two snapshots or baseline against worktree.

```bash
autopsy diff [--before <id>] [--after <id>] [-r <repo>] [-f <format>]
```

| Flag | Description |
|------|-------------|
| `--before <id>` | Before snapshot ID (default: latest) |
| `--after <id>` | After snapshot ID (default: current worktree) |

**Exit codes:** 0 (success), 3 (error)

---

### `autopsy verify`
Evaluate invariant rules against current snapshot or diff.

```bash
autopsy verify [--strict] [--invariants-file <path>] [--baseline-id <id>] [-r <repo>] [-f <format>]
```

---

### `autopsy explain`
Explain evidence receipt and provenance for a finding or symbol.

```bash
autopsy explain <target> [-r <repo>] [-f <format>]
```

| Argument | Description |
|----------|-------------|
| `target` | Finding ID or symbol ID |

---

### `autopsy symbols`
List symbols in stable-ID order with cursor pagination.

```bash
autopsy symbols [--limit <n>] [--offset <n>] [--kind <kind>] [--snapshot-id <id>] [-r <repo>] [-f <format>]
```

| Flag | Description |
|------|-------------|
| `--limit` | Max entries (default: 50, max 1000) |
| `--offset` | Zero-based offset (default: 0) |
| `--kind` | Filter: `function`, `method`, `class`, `interface`, `type`, `enum`, `variable` |
| `--snapshot-id` | Analyze stored snapshot |

---

### `autopsy find`
Search symbols by stable ID, qualified name, or path (case-insensitive).

```bash
autopsy find <pattern> [--kind <kind>] [--name-only] [--limit <n>] [--offset <n>] [--snapshot-id <id>] [-r <repo>] [-f <format>]
```

| Flag | Description |
|------|-------------|
| `pattern` | Case-insensitive substring match |
| `--kind` | Restrict to symbol kind |
| `--name-only` | Match qualified names/paths only |
| `--limit` | Max entries (default: 50, max 1000) |
| `--offset` | Zero-based offset (default: 0) |

---

### `autopsy map`
Bounded graph projection: kind counts, package counts, top-N by degree.

```bash
autopsy map [--top <n>] [--under <path>] [--snapshot-id <id>] [-r <repo>] [-f <format>]
```

| Flag | Description |
|------|-------------|
| `--top` | Top-N by degree (default: 25, max 500) |
| `--under` | Restrict to path prefix |

---

### `autopsy edges`
List 1-hop edges for a symbol with cursor pagination.

```bash
autopsy edges --source <src> [--direction <dir>] [--kind <kind>] [--limit <n>] [--offset <n>] [--snapshot-id <id>] [-r <repo>] [-f <format>]
```

| Flag | Description |
|------|-------------|
| `--source` | Source symbol ID or qualified name |
| `--direction` | `forward`, `backward`, `bidirectional` |
| `--kind` | Filter by edge kind |

---

### `autopsy session`
Session management subcommands.

```bash
autopsy session <start|record|show|close|report|list> [args...]
```

| Subcommand | Description |
|------------|-------------|
| `start` | Open new forensic session |
| `record` | Record evidence step (exit code, snapshot) |
| `show` | Print session record |
| `close` | Close session, emit receipt |
| `report` | Generate forensic trajectory report |
| `list` | List all sessions |

---

### `autopsy workspace`
Multi-repo workspace registry.

```bash
autopsy workspace <register|list|remove> [args...]
```

---

### `autopsy git`
Native Git engine operations.

```bash
autopsy git <galaxy|checkout|revert|bisect|blame|frame> [args...]
```

---

### `autopsy doctor`
Verify repository configuration, storage integrity, analyzer health.

```bash
autopsy doctor [-r <repo>] [-f <format>]
```

---

### `autopsy status`
Read daemon health, active repository, snapshot, cursor, storage state.

```bash
autopsy status [-r <repo>] [-f <format>]
```

---

### `autopsy analytics-report`
Fetch daemon analytics report for active repository.

```bash
autopsy analytics-report [--format <fmt>] [--compact] [--evidence] [--state <state>] [--severity <sev>]
```

---

### `autopsy active-repo`
Read daemon-owned active repository and runtime identity.

```bash
autopsy active-repo [-f <format>]
```

---

### `autopsy events`
Replay persisted daemon events after sequence cursor.

```bash
autopsy events [--since-seq <n>]
```

---

### `autopsy disconnect`
Release this CLI client's daemon lease.

```bash
autopsy disconnect
```

---

### `autopsy reauth`
Re-authenticate with daemon (loopback token refresh).

```bash
autopsy reauth
```

---

### `autopsy retry`
Retry last failed operation.

```bash
autopsy retry
```

---

### `autopsy tools`
Emit machine-readable tool specification.

```bash
autopsy tools
```

---

### `autopsy version`
Display version and adapter capabilities.

```bash
autopsy version
```

---

## Output Formats

### Text (Default)
Human-readable formatted output with colors.

### JSON
Machine-readable canonical JSON.

```json
{
  "verdict": "PASS",
  "coverage_state": "VERIFIED",
  "evidence_receipt": {
    "digest": "blake3:a1b2c3d4...",
    "algorithm": "BLAKE3"
  },
  "findings": [...]
}
```

### SARIF
Static Analysis Results Interchange Format for IDE integration.

```json
{
  "version": "2.1.0",
  "runs": [{
    "tool": { "driver": { "name": "autopsy", "version": "0.6.0" }},
    "results": [...]
  }]
}
```

---

## Daemon Commands (via `autopsy-daemon`)

### `autopsy-daemon`
Start the daemon server.

```bash
autopsy-daemon [--port <port>] [--host <host>] [--token <token>]
```

| Flag | Default | Description |
|------|---------|-------------|
| `--port` | 3333 | TCP port |
| `--host` | 127.0.0.1 | Bind address |
| `--token` | Auto | Loopback auth token |

### Health Check
```bash
curl -H "Authorization: Bearer <token>" http://127.0.0.1:3333/api/v1/health
```

### API Endpoints

| Method | Path | Description |
|--------|------|-------------|
| GET | `/api/v1/health` | Health check |
| POST | `/api/v1/baseline` | Create baseline |
| POST | `/api/v1/verify` | Run verification |
| POST | `/api/v1/impact` | Compute impact |
| POST | `/api/v1/diff` | Compute diff |
| GET | `/api/v1/symbols` | List symbols |
| POST | `/api/v1/find` | Search symbols |
| GET | `/api/v1/impact` | Get impact |
| WS | `/api/v1/ws` | Live events |

### Authentication
All protected endpoints require:
```
Authorization: Bearer <loopback_token>
```

Token is auto-generated on daemon start and printed to stderr.

---

## Environment Variables

| Variable | Default | Description |
|----------|---------|-------------|
| `SYNEVID_DAEMON_URL` | `http://127.0.0.1:3333` | Daemon endpoint |
| `SYNEVID_LOOPBACK_TOKEN` | Auto | Auth token |
| `SYNEVID_OFFLINE` | `false` | Force offline mode |
| `RUST_LOG` | `info` | Log level |
| `RUST_BACKTRACE` | `1` | Backtraces on panic |

---

## Configuration File: `autopsy.toml`

```toml
config_version = "0.0.1"

[repository]
roots = ["."]
include = ["**/*.rs", "**/*.ts", "**/*.py", "**/*.go"]
exclude = [
    "**/node_modules/**",
    "**/dist/**",
    "**/target/**",
    "**/.git/**",
    "**/.autopsy/**"
]
max_file_bytes = 1048576

[analysis]
languages = ["rust"]
max_traversal_depth = 10
max_traversal_nodes = 1000
strict_mode = false
default_profile = "pr"

[cache]
directory = ".autopsy/cache"

[storage]
db_path = ".autopsy/storage.db"
enable_wal = true

[analysis.budgets]
max_traversal_nodes = 10000
max_file_bytes = 10485760
max_memory_mb = 512
```

---

## Invariants Configuration: `.autopsy/invariants.yml`

```yaml
version: "0.0.1"
invariants:
  - id: "NO_NEW_DEPENDENT_CYCLES"
    kind: "no_new_cycle"
    description: "Prevent introduction of new circular dependency SCCs"
    severity: "error"

  - id: "PUBLIC_API_CONTRACT_COMPATIBILITY"
    kind: "api_compatibility"
    description: "Prevent breaking public signature or contract changes"
    severity: "error"

  - id: "CLEAN_ARCHITECTURE_LAYERS"
    kind: "layers"
    description: "Enforce unidirectional layer dependencies"
    severity: "error"
    layers:
      - name: "presentation"
        paths: ["src/ui/**"]
        may_depend_on: ["domain", "data"]
      - name: "domain"
        paths: ["src/domain/**"]
        may_depend_on: ["data"]
      - name: "data"
        paths: ["src/data/**"]
        may_depend_on: []
```

### Invariant Kinds

| Kind | Description |
|------|-------------|
| `no_new_cycle` | No new dependency cycles |
| `api_compatibility` | No breaking public API changes |
| `layers` | Layer dependency enforcement |
| `no_unused_public` | No unused public symbols |
| `no_dead_code` | No unreachable code |
| `contract_compatibility` | Contract compatibility |
| `forbidden_dependency` | Forbidden dependency paths |
| `max_fan_out` | Maximum fan-out limit |
| `max_fan_in` | Maximum fan-in limit |

---

## Exit Code Reference

| Code | Name | Action |
|------|------|--------|
| 0 | PASS | Success, continue |
| 2 | POLICY_FAIL | Review violations, fix code |
| 3 | ANALYSIS_ERROR | Check config, run `autopsy doctor` |
| 4 | UNSUPPORTED | Review unsupported constructs, adjust invariants |

---

## Examples

```bash
# Initialize new repo
autopsy init

# Full offline analysis
autopsy --offline baseline
autopsy --offline verify --strict
autopsy --offline impact -s "calculate" --format json

# With daemon
autopsy baseline --persist
autopsy verify --baseline-id <id>
autopsy impact -s "UserService.getUser" --profile callers --top-k 10

# Daemon mode
autopsy status
autopsy analytics-report --format json --compact
autopsy session start
autopsy session record --session-id <id> -- baseline --offline
autopsy session close --session-id <id>
autopsy session report --session-id <id>
```

---

## Help

```bash
autopsy --help
autopsy <command> --help
autopsy tools  # Machine-readable tool spec
```