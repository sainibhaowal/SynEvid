# Evidence Fixtures

Organized evidence fixtures for deterministic testing.

---

## Structure

```
docs/evidence/
├── fixtures/
│   ├── core/              # Core engine verification
│   ├── adapters/          # Language adapter verification
│   ├── integration/       # Cross-crate integration
│   ├── chaos/             # Falsification evidence
│   ├── stress/            # Performance evidence
│   ├── security/          # Sandboxing evidence
│   ├── soap/              # SOAP protocol evidence
│   ├── browser/           # Playwright evidence
│   └── electron/          # Electron evidence
├── verification/          # Verification procedures
├── benchmarks/            # Benchmark evidence
├── security/              # Security audits
└── fixtures/              # Fixture manifests
```

---

## Fixture Categories

### Core Engine (`fixtures/core/`)
- Symbol extraction verification
- Graph construction evidence
- Envelope serialization
- Storage engine integrity

### Adapters (`fixtures/adapters/`)
- TypeScript adapter conformance
- Python adapter conformance
- Go adapter conformance
- Rust adapter conformance
- Java adapter conformance
- C# adapter conformance

### Integration (`fixtures/integration/`)
- Repository lifecycle
- Git operations
- Daemon lifecycle
- Impact analysis
- Verification engine
- Session timeline
- Evidence receipts
- Storage bounds
- Cross-client digest parity

### Chaos (`fixtures/chaos/`)
- SQLite corruption recovery
- Git pack truncation
- Object deletion
- Daemon kill/resume
- Client disconnect
- Auth expiration
- Concurrent modification
- Dynamic imports
- Budget exhaustion
- Dirty worktree
- Read-only permissions

### Stress (`fixtures/stress/`)
- Memory bounds
- CPU stress
- Large repository
- Concurrent clients
- Canvas FPS

### Security (`fixtures/security/`)
- Path traversal blocked
- Symlink escape blocked
- Resource bounds enforced
- Zero subprocess execution
- Zero network sockets

### SOAP (`fixtures/soap/`)
- Envelope validation
- Fault handling
- MTOM/XOP attachments
- WS-Addressing
- WS-Security

### Browser (`fixtures/browser/`)
- Accessibility (axe-core)
- UI state transitions
- User interactions
- Visual regression
- SOAP in browser
- UI stress
- System stress
- Chaos/falsification

### Electron (`fixtures/electron/`)
- Smoke test
- Full lifecycle
- Packaged runtime parity
- Stress
- SOAP in Electron
- Security

---

## Fixture Format

Each fixture contains:
- `input/` — Input artifacts (repos, configs, requests)
- `expected/` — Expected outputs (envelopes, receipts, logs)
- `manifest.json` — Test metadata and expectations

### Manifest Schema
```json
{
  "fixture": "unique-name",
  "category": "core|adapters|integration|chaos|stress|security|soap|browser|electron",
  "description": "Human-readable description",
  "source": "source-fixture-name",
  "expected": {
    "verdict": "PASS|FAIL|PARTIAL|UNKNOWN",
    "coverage": "VERIFIED|PARTIAL|UNKNOWN",
    "digest": "blake3:...",
    "findings": 0
  }
}
```

---

## Usage

### Loading Fixtures
```rust
use crate::support::fixtures;

let fixture = fixtures::load("core/symbol_extraction")?;
```

### Verification
```rust
use crate::support::evidence;

evidence::verify_receipt(&envelope)?;
```

---

## Maintenance

### Adding Fixtures
1. Create directory under appropriate category
2. Add `input/` and `expected/` artifacts
3. Create `manifest.json`
4. Update this README

### Regenerating Expected Output
```bash
make generate-golden
```

### Validation
```bash
sha256sum -c SHA256SUMS.txt
cargo test -p schema_validation --lib
```