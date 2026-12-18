# Test Execution Guide

Complete guide for running tests locally and in CI.

---

## Prerequisites

### Required Toolchain
| Tool | Version | Install |
|------|---------|---------|
| Rust | 1.90+ | `rustup default stable` |
| Node.js | 22+ | `winget install OpenJS.NodeJS` |
| npm | 11+ | Included with Node.js |
| Playwright browsers | Latest | `npx playwright install --with-deps` |
| Git | 2.40+ | System package manager |

### Verification
```bash
rustc --version   # 1.90+
node --version    # 22+
npm --version     # 11+
cargo --version   # 1.90+
```

---

## Local Test Execution

### Build All Binaries
```bash
# Build all crates in release mode
cargo build --workspace --release --all-targets

# Verify binaries
ls target/release/autopsy*.exe
```

### Unit Tests
```bash
# All unit tests
cargo test --workspace --lib --all-targets -- --nocapture

# Specific crate
cargo test -p autopsy-symbols --lib -- --nocapture
cargo test -p autopsy-graph --lib -- --nocapture
cargo test -p autopsy-envelope --lib -- --nocapture

# With output
cargo test --workspace --lib -- --nocapture 2>&1 | head -100
```

### Integration Tests
```bash
# All integration tests
cargo test --workspace --test integration -- --nocapture

# Specific test
cargo test -p tests_integration --lib test_repo_lifecycle_minimal -- --nocapture
cargo test -p tests_integration --lib test_impact_analysis -- --nocapture
```

### Chaos/Falsification Tests
```bash
cargo test --workspace --test chaos -- --nocapture

# Specific scenario
cargo test -p tests_chaos --lib test_corrupt_sqlite_wal -- --nocapture
```

### Stress Tests
```bash
cargo test --workspace --test stress -- --nocapture
```

### SOAP Protocol Tests
```bash
cargo test --workspace --test soap -- --nocapture
```

### Security Tests
```bash
cargo test --workspace --test security -- --nocapture
```

### CLI/TUI/MCP E2E Tests
```bash
cargo test --workspace --test cli-e2e -- --nocapture
```

### Schema Validation
```bash
cargo test -p schema_validation --lib -- --nocapture
```

---

## Browser E2E Tests (Playwright)

### Prerequisites
```bash
cd apps/web
npm ci
npx playwright install --with-deps
```

### Start Development Server
```bash
# Terminal 1: Start web dev server
cd apps/web && npm run dev
# Server runs at http://localhost:3000

# Terminal 2: Start daemon
cargo run --bin autopsy-daemon -- --port 3333
```

### Run Playwright Tests
```bash
cd apps/web

# All tests, all browsers (CI mode)
npx playwright test --reporter=line

# Headed mode (visible browser)
npx playwright test --headed

# Debug mode
npx playwright test --debug

# Specific test
npx playwright test --grep="accessibility"

# Specific project (browser config)
npx playwright test --project=chromium
npx playwright test --project=firefox
npx playwright test --project=webkit
npx playwright test --project=chromium-reduced-motion
npx playwright test --project=chromium-high-contrast

# Update visual baselines
npx playwright test --update-snapshots

# View HTML report
npx playwright show-report
```

### Playwright Projects (16 Browser Configs + 4 Specialized)

Matrix projects ignore the specialized spec dirs (`a11y/soap/stress/chaos`)
so those specs run once under their dedicated projects (`a11y`, `soap`,
`stress`, `chaos`) instead of duplicated 17×. Per-PR CI gates only
`--project=a11y --project=chromium e2e/a11y e2e/states` (evidence 133);
weekly `playwright-full.yml` runs chromium + all specialized projects.

| Project | Browser | Mode |
|---------|---------|------|
| `chromium` | Chromium | Default |
| `firefox` | Firefox | Default |
| `webkit` | WebKit | Default |
| `chromium-headless-shell` | Chromium | Headless Shell |
| `chromium-reduced-motion` | Chromium | Reduced Motion |
| `firefox-reduced-motion` | Firefox | Reduced Motion |
| `webkit-reduced-motion` | WebKit | Reduced Motion |
| `chromium-high-contrast` | Chromium | High Contrast |
| `firefox-high-contrast` | Firefox | High Contrast |
| `webkit-high-contrast` | WebKit | High Contrast |
| `chromium-reduced-motion-high-contrast` | Chromium | Both |
| `firefox-reduced-motion-high-contrast` | Firefox | Both |
| `webkit-reduced-motion-high-contrast` | WebKit | Both |
| `chromium-headless-shell-reduced-motion` | Chromium | Headless + Reduced |
| `chromium-headless-shell-high-contrast` | Chromium | Headless + High Contrast |
| `chromium-headless-shell-reduced-motion-high-contrast` | Chromium | Headless + Both |

---

## Electron E2E Tests

### Prerequisites
```bash
cd apps/desktop-electron
npm ci
npm run build
```

### Run Tests
```bash
# All Electron tests
npm test

# Specific test suites
npm run test:smoke
npm run test:e2e
npm run test:packaged
npm run test:stress
npm run test:soap
npm run test:security

# With visible window
npm run test:headed
```

### Smoke Test with Real Repository
```bash
# Build first
cargo build --release --bin autopsy-daemon
npm run build

# Run smoke test against real fixture
SYNEVID_TEST_REPO=../../tests/fixtures/repos/minimal npm run test:smoke
```

---

## Schema Validation

```bash
# All schema tests
cargo test -p schema_validation --lib -- --nocapture

# Python validation
python3 scripts/verify/validate-schemas.py

# Manual schema check
python3 -m json.tool tests/fixtures/golden/schemas/evidence-envelope.schema.json > /dev/null && echo "OK"
```

---

## Coverage Reports

```bash
# Generate Rust coverage (lcov)
cargo llvm-cov --workspace --lcov --output-path lcov.info

# Generate HTML report
genhtml lcov.info -o coverage-report

# Open report
# Linux: xdg-open coverage-report/index.html
# macOS: open coverage-report/index.html
# Windows: start coverage-report/index.html

# Check thresholds
python3 scripts/coverage/check-coverage.py lcov.info 95 90
```

---

## Determinism Verification

```bash
# 100-run snapshot determinism
./scripts/verify/verify-determinism.sh

# Or manually
cargo test -p autopsy-repo -- test_compute_snapshot_id_golden_100_runs -- --nocapture
cargo test -p autopsy-tests -- test_e2e_snapshot_id_100_runs_determinism -- --nocapture
SYNEVID_FULL_HISTORY_DETERMINISM=1 cargo test -p autopsy-cli --test step44_cli_extensions gate_a_history_report_is_byte_identical_across_one_hundred_runs -- --exact --nocapture
```

---

## Architecture Boundary Verification

```bash
./scripts/verify/verify-arch-boundaries.sh
```

Checks:
- No LLM dependencies in core crates
- Zero subprocess execution in core
- Zero network sockets in core
- Clean dependency inversion

---

## Schema Validation

```bash
python3 scripts/verify/validate-schemas.py
python3 -c 'import tomllib, yaml, json; tomllib.load(open("autopsy.toml","rb")); yaml.safe_load(open(".autopsy/invariants.yml")); json.load(open(".autopsy/baseline.json")); print("All engine configuration files validated.")'
```

---

## Cross-Platform Verification

```bash
./scripts/verify/verify-cross-platform.sh
```

Verifies:
- CRLF/LF line ending determinism
- Path separator normalization
- Concurrent cache write resilience

---

## Full CI Pipeline (Local Simulation)

```bash
# Run all checks in sequence
make pre-commit
make check-schema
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
make check-arch
make check-schema
make test-determinism
make coverage-threshold
```

Or single command:
```bash
make ci
```

---

## Environment Variables

| Variable | Purpose | Default |
|----------|---------|---------|
| `SYNEVID_DAEMON_URL` | Daemon endpoint | `http://127.0.0.1:3333` |
| `SYNEVID_LOOPBACK_TOKEN` | Auth token | Auto-generated |
| `SYNEVID_TEST_MODE` | Enable test hooks | `1` |
| `SYNEVID_FULL_HISTORY_DETERMINISM` | Full history determinism | `1` |
| `SYNEVID_TEST_REPO` | Test repo path (Electron) | - |
| `RUST_LOG` | Log level | `info` |

---

## Troubleshooting

### Common Issues

| Issue | Cause | Fix |
|-------|-------|-----|
| `cargo test` hangs | Daemon not responding | Kill existing daemon: `taskkill /F /IM autopsy-daemon.exe` |
| Playwright timeout | Dev server not ready | Wait for `npm run dev` to show "ready" |
| Electron tests fail | App not built | Run `npm run build` in `apps/desktop-electron` |
| Schema validation fails | Schema mismatch | Update golden fixtures: `make generate-golden` |
| Determinism fails | Non-deterministic code | Check for HashMap iteration, timestamps |

### Debug Mode
```bash
# Rust tests with full output
cargo test --workspace --lib -- --nocapture

# Playwright debug
cd apps/web && npx playwright test --debug

# Electron debug
cd apps/desktop-electron && npm run test:debug
```

### Logs
```bash
# Daemon logs
RUST_LOG=debug cargo run --bin autopsy-daemon

# Playwright traces
# Available in apps/web/playwright-report/

# Electron logs
# Available in apps/desktop-electron/test-results/
```

---

## CI Environment Notes

### GitHub Actions
- Ubuntu: Rust, Node, Playwright, Electron (Linux)
- macOS: Rust, Node, Electron (macOS)
- Windows: Rust, Node, Electron (Windows)

### Self-Hosted Requirements
- Rust 1.90+
- Node 22+
- 16 GB RAM minimum
- 50 GB disk space
- Chrome, Firefox, WebKit installed

---

## Test Data Management

### Fixtures
```bash
# List all fixtures
ls tests/fixtures/repos/

# Inspect fixture
cat tests/fixtures/repos/minimal/MANIFEST.json
```

### Golden Fixtures
```bash
# Verify integrity
sha256sum -c tests/fixtures/golden/digests/SHA256SUMS.txt

# Regenerate (after schema changes)
make generate-golden
```

### Test Artifacts
```bash
# Clean test artifacts
cargo clean
rm -rf apps/web/test-results apps/web/playwright-report
rm -rf apps/desktop-electron/test-results
```

---

## Performance Baselines

| Test Suite | Expected Time | Max Time |
|------------|---------------|----------|
| Unit tests | ~30s | 60s |
| Integration | ~60s | 120s |
| Chaos | ~30s | 60s |
| Stress | ~60s | 120s |
| Playwright (16 browsers) | ~300s | 600s |
| Electron | ~60s | 120s |

---

## Continuous Integration

### GitHub Actions
All tests run in `.github/workflows/ci.yml`:
- `rust`: Lint, format, unit, integration, chaos, stress, SOAP, security, CLI E2E
- `web`: Playwright (16 browsers)
- `electron`: Electron tests (Windows)
- `coverage`: Generate lcov, HTML report
- `gate`: Final gate on main branch

### Pre-commit
```bash
pre-commit run --all-files
```

Hooks:
- `rustfmt`, `clippy`, `cargo test --lib`
- `shellcheck`, `ruff`, `pre-commit-hooks`
- Schema validation, license headers, secret detection