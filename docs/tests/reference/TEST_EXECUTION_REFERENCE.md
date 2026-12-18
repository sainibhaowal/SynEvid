# Test Execution Reference

Quick reference for all test execution commands and patterns.

---

## Quick Commands

```bash
# All Rust tests
cargo test --workspace --lib --all-targets -- --nocapture

# All integration tests
cargo test --workspace --test integration -- --nocapture

# Chaos tests
cargo test --workspace --test chaos -- --nocapture

# Stress tests
cargo test --workspace --test stress -- --nocapture

# SOAP tests
cargo test --workspace --test soap -- --nocapture

# Security tests
cargo test --workspace --test security -- --nocapture

# CLI E2E tests
cargo test --workspace --test cli-e2e -- --nocapture

# Schema validation
cargo test -p schema_validation --lib -- --nocapture
```

## Browser E2E (Playwright)

```bash
cd apps/web
npm ci
npx playwright install --with-deps

# Start services
cargo run --bin autopsy-daemon -- --port 3333 &
npm run dev &

# Run tests
npx playwright test --reporter=line           # All tests
npx playwright test --headed                  # Headed mode
npx playwright test --project=chromium        # Specific browser
npx playwright test --project=stress          # Stress project
npx playwright test --project=chaos           # Chaos project
npx playwright test --update-snapshots        # Update baselines

# Per-PR gated scope (CI playwright job; evidence 133):
npx playwright test --project=a11y --project=chromium e2e/a11y e2e/states
# Matrix projects testIgnore a11y/soap/stress/chaos dirs, so specialized
# specs run once under their dedicated projects instead of 16x.
# Weekly-only visual/soap/stress/chaos suites are not yet rewritten against
# the real cockpit (known gap, see BEHAVIORAL_COVERAGE_MATRIX #11).
```

## Electron Tests

```bash
cd apps/desktop-electron
npm ci
npm run build
npm test                    # All tests
npm run test:smoke          # Smoke only
npm run test:e2e            # E2E
npm run test:packaged       # Packaged
npm run test:stress         # Stress
npm run test:soap           # SOAP
npm run test:security       # Security

# Smoke with real repo
SYNEVID_TEST_REPO=../../tests/fixtures/repos/minimal npm run test:smoke
```

## Schema Validation

```bash
cargo test -p schema_validation --lib -- --nocapture
python3 scripts/verify/validate-schemas.py
```

## Determinism

```bash
./scripts/verify/verify-determinism.sh
```

## Architecture

```bash
./scripts/verify/verify-arch-boundaries.sh
```

## Cross-Platform

```bash
./scripts/verify/verify-cross-platform.sh
```

## Coverage

```bash
cargo llvm-cov --workspace --lcov --output-path lcov.info
genhtml lcov.info -o coverage-report
python3 scripts/coverage/check-coverage.py lcov.info 95 90
```

Measured baseline (2026-12-13, `--workspace --lib`): **65.46% lines**
(regions 64.36%); branch % unmeasurable via lcov. Target NOT met.
See `docs/evidence/133-phase11-playwright-mutation-adapters.md` §6.

## Mutation Testing

Requires `cargo install cargo-mutants --locked`. Baseline subset
(envelope + repo) is the default; measured **93.16%** (109/117 viable)
on 2026-12-13. The ≥80% gate (spec §11) is enforced by
`scripts/verify/check-mutation-score.py` in weekly CI and via make:

```bash
make mutation            # envelope+repo subset + >=80% gate
make mutation-workspace  # full workspace (hours, unmeasured baseline)
cargo mutants -p autopsy-envelope -p autopsy-repo --timeout 120 --output mutants.out
python3 scripts/verify/check-mutation-score.py mutants.log 80
```

## Benchmarks (Criterion)

Bench targets live in `crates/*/benches/*.rs` (`harness = false`):

```bash
bash scripts/benchmarks/run-benchmarks.sh   # discovers + runs each target, saves baseline 'main'
cargo bench -p autopsy-envelope --bench envelope_canonical -- --test   # smoke
cargo bench -p autopsy-temporal --bench git_walk -- --test            # smoke
```

Run targets explicitly with `--bench`: `--workspace` passes Criterion
flags to libtest binaries and fails. The Python `benchmarks/` harness is
separate and fail-closed (not evaluable; evidence 108).

## Pre-commit

```bash
pre-commit run --all-files
```

## Full CI

```bash
make ci
```

## Environment Variables

| Variable | Default | Description |
|----------|---------|-------------|
| `SYNEVID_DAEMON_URL` | `http://127.0.0.1:3333` | Daemon URL |
| `SYNEVID_LOOPBACK_TOKEN` | Auto | Auth token |
| `SYNEVID_TEST_MODE` | `1` | Test mode |
| `SYNEVID_TEST_REPO` | — | Test repo (Electron) |
| `RUST_LOG` | `info` | Log level |
| `RUST_BACKTRACE` | `1` | Backtraces |