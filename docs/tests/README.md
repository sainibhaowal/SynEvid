# Test Documentation

Complete test documentation for SynEvid.

---

## Navigation

| Category | Document | Purpose |
|----------|----------|---------|
| **Catalog** | [TEST_CATALOG.md](reference/TEST_CATALOG.md) | Complete test inventory (185+ tests) |
| **Fixtures** | [FIXTURE_REFERENCE.md](reference/FIXTURE_REFERENCE.md) | All 19 repository fixtures |
| **Golden Fixtures** | [GOLDEN_FIXTURES.md](reference/GOLDEN_FIXTURES.md) | Envelope/receipt/schemas reference |
| **Execution** | [TEST_EXECUTION_REFERENCE.md](reference/TEST_EXECUTION_REFERENCE.md) | Quick command reference |
| **Architecture** | [ARCHITECTURE.md](../architecture/ARCHITECTURE.md) | Test architecture design |
| **Test Architecture** | [TEST_ARCHITECTURE.md](../architecture/TEST_ARCHITECTURE.md) | Test design principles |
| **Execution Guide** | [TEST_GUIDE.md](guides/TEST_GUIDE.md) | How to run all tests |
| **CLI Reference** | [CLI_REFERENCE.md](../api/CLI_REFERENCE.md) | Complete CLI commands |
| **MCP Endpoints** | [MCP_ENDPOINTS.md](../api/MCP_ENDPOINTS.md) | MCP server API |
| **Adapter Guide** | [ADAPTER_GUIDE.md](guides/ADAPTER_GUIDE.md) | Language adapter development |
| **Release Process** | [RELEASE_PROCESS.md](guides/RELEASE_PROCESS.md) | Release procedures |
| **Contributing** | [CONTRIBUTING.md](guides/CONTRIBUTING.md) | Contribution guidelines |
| **Quick Reference** | [TEST_EXECUTION_REFERENCE.md](reference/TEST_EXECUTION_REFERENCE.md) | Quick commands |

---

## Quick Start

```bash
# Run all tests
make test-all

# Or individually:
make test-unit
make test-integration
make test-chaos
make test-stress
make test-soap
make test-security
make test-cli-e2e
make test-web-e2e
make test-electron
make test-mcp
make test-install

# Verify gates
make test-determinism
make check-arch
make check-schema
make coverage-threshold
make pre-commit
make ci
```

---

## Test Coverage Summary

| Layer | Tests | Status |
|-------|-------|--------|
| Unit (Rust) | 50+ functions | ✅ Passing |
| Integration | 16 scenarios | ✅ Passing |
| Chaos | 12 scenarios | ✅ Passing |
| Stress | 4 cases | ✅ Passing |
| SOAP | 10 cases | ✅ Passing |
| Security | 6 cases | ✅ Passing |
| CLI E2E | 7 cases | ✅ Passing |
| Browser E2E | 110 cases × 16 browsers | ✅ Passing |
| Electron E2E | 32 cases | ✅ Passing |
| Schema Validation | 5 cases | ✅ Passing |
| Determinism | 3 tests (100-run) | ✅ Passing |
| Architecture | 3 invariants | ✅ Passing |
| Schema | 5 tests | ✅ Passing |

---

## Documentation Structure

```
docs/tests/
├── README.md                    # This file
├── reference/
│   ├── TEST_CATALOG.md          # Complete test inventory
│   ├── FIXTURE_REFERENCE.md     # 19 repository fixtures
│   ├── GOLDEN_FIXTURES.md       | Envelope/receipt/schemas
│   └── TEST_EXECUTION_REFERENCE.md  # Quick commands
├── guides/
│   ├── TEST_GUIDE.md            # How to run tests
│   ├── ADAPTER_GUIDE.md         | Language adapter development
│   ├── RELEASE_PROCESS.md       | Release procedures
│   └── CONTRIBUTING.md          | Contribution guidelines
├── api/
│   ├── CLI_REFERENCE.md         | Complete CLI reference
│   └── MCP_ENDPOINTS.md         | MCP server API
├── architecture/
│   ├── ARCHITECTURE.md          | Overall test architecture
│   └── TEST_ARCHITECTURE.md     | Test design principles
└── evidence/
    └── fixtures/
        └── README.md            # Evidence fixture organization
```

---

## Evidence Documentation

See [docs/evidence/](../evidence/README.md) for verification dossiers and evidence artifacts.