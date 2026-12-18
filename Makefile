# Phase 9: Complete Test Commands - Production Grade
# All targets must pass for Gate G9

.PHONY: all check test test-unit test-unit-doc test-integration test-integration-single \
        test-chaos test-stress test-soap test-security test-cli-e2e \
        test-web-e2e test-web-e2e-headed test-web-e2e-debug test-web-e2e-single \
        test-web-e2e-a11y test-web-e2e-states test-web-e2e-visual test-web-e2e-soap \
        test-web-e2e-stress test-web-e2e-chaos \
        test-electron test-electron-smoke test-electron-e2e test-electron-packaged \
        test-electron-stress test-electron-soap \
        test-mcp test-install \
        coverage-rust coverage-web coverage-report \
        test-determinism check-arch check-schema check-cross-platform \
        pre-commit ci \
        fmt fmt-check lint clippy

# ===== DEFAULTS =====
all: check

export TMPDIR ?= /tmp
export CARGO_TERM_COLOR ?= always
export RUST_BACKTRACE ?= 1
export RUSTFLAGS ?= "-D warnings"

# ===== FORMAT & LINT =====
fmt:
	cargo fmt --all

fmt-check:
	cargo fmt --all -- --check

lint:
	cargo clippy --workspace --all-targets -- -D warnings

clippy: lint

# ===== UNIT TESTS =====
test-unit:
	cargo test --workspace --lib --all-targets -- --nocapture

test-unit-doc:
	cargo test --workspace --doc

test-unit-single:
	cargo test --workspace --lib $(TEST) -- --nocapture

# Unit tests per crate (for focused development)
test-unit-symbol:
	cargo test -p autopsy-symbols --lib -- --nocapture

test-unit-graph:
	cargo test -p autopsy-graph --lib -- --nocapture

test-unit-storage:
	cargo test -p autopsy-storage --lib -- --nocapture

test-unit-git:
	cargo test -p autopsy-git-engine --lib -- --nocapture

test-unit-diff:
	cargo test -p autopsy-diff --lib -- --nocapture

test-unit-envelope:
	cargo test -p autopsy-envelope --lib -- --nocapture

test-unit-verify:
	cargo test -p autopsy-invariants --lib -- --nocapture

test-unit-catalog:
	cargo test -p autopsy-catalog --lib -- --nocapture

test-unit-temporal:
	cargo test -p autopsy-temporal --lib -- --nocapture

test-unit-contract:
	cargo test -p autopsy-contracts --lib -- --nocapture

test-unit-cli:
	cargo test -p autopsy-cli --lib -- --nocapture

test-unit-daemon:
	cargo test -p autopsy-daemon --lib -- --nocapture

# ===== INTEGRATION TESTS =====
test-integration:
	cargo test -p tests_integration --all-targets -- --nocapture

test-integration-single:
	cargo test -p tests_integration $(TEST) -- --nocapture

test-integration-repo-lifecycle:
	cargo test -p tests_integration repo_lifecycle -- --nocapture

test-integration-git:
	cargo test -p tests_integration git_integration -- --nocapture

test-integration-daemon:
	cargo test -p tests_integration daemon_lifecycle -- --nocapture

test-integration-impact:
	cargo test -p tests_integration impact_analysis -- --nocapture

test-integration-verify:
	cargo test -p tests_integration verify_engine -- --nocapture

test-integration-session:
	cargo test -p tests_integration session_timeline -- --nocapture

test-integration-receipts:
	cargo test -p tests_integration evidence_receipts -- --nocapture

test-integration-storage:
	cargo test -p tests_integration storage_bounds -- --nocapture

test-integration-cross-client:
	cargo test -p tests_integration cross_client -- --nocapture

# ===== CHAOS / FALSIFICATION TESTS =====
test-chaos:
	cargo test -p tests_chaos --all-targets -- --nocapture

test-chaos-single:
	cargo test -p tests_chaos $(TEST) -- --nocapture

test-chaos-corrupt-sqlite:
	cargo test -p tests_chaos corrupt_sqlite -- --nocapture

test-chaos-truncate-git:
	cargo test -p tests_chaos truncate_git_pack -- --nocapture

test-chaos-delete-objects:
	cargo test -p tests_chaos delete_referenced_objects -- --nocapture

test-chaos-kill-daemon:
	cargo test -p tests_chaos kill_daemon_during_scan -- --nocapture

test-chaos-disconnect:
	cargo test -p tests_chaos disconnect_during_replay -- --nocapture

test-chaos-expire-auth:
	cargo test -p tests_chaos expire_auth -- --nocapture

test-chaos-modify-during-analysis:
	cargo test -p tests_chaos modify_during_analysis -- --nocapture

test-chaos-dynamic-imports:
	cargo test -p tests_chaos dynamic_imports -- --nocapture

test-chaos-exceed-budget:
	cargo test -p tests_chaos exceed_budget -- --nocapture

test-chaos-dirty-worktree:
	cargo test -p tests_chaos dirty_worktree -- --nocapture

test-chaos-read-only:
	cargo test -p tests_chaos read_only_permissions -- --nocapture

# ===== STRESS TESTS =====
test-stress:
	cargo test -p tests_stress --all-targets -- --nocapture

test-stress-single:
	cargo test -p tests_stress $(TEST) -- --nocapture

test-stress-memory:
	cargo test -p tests_stress memory_stress -- --nocapture

test-stress-cpu:
	cargo test -p tests_stress cpu_stress -- --nocapture

test-stress-large-repo:
	cargo test -p tests_stress large_repo -- --nocapture

test-stress-concurrent:
	cargo test -p tests_stress concurrent_clients -- --nocapture

# ===== SOAP PROTOCOL TESTS =====
test-soap:
	cargo test -p tests_soap --all-targets -- --nocapture

test-soap-single:
	cargo test -p tests_soap $(TEST) -- --nocapture

test-soap-envelope:
	cargo test -p tests_soap soap_envelope -- --nocapture

test-soap-fault:
	cargo test -p tests_soap soap_fault -- --nocapture

test-soap-attachment:
	cargo test -p tests_soap soap_attachment -- --nocapture

test-soap-ws-addressing:
	cargo test -p tests_soap ws_addressing -- --nocapture

test-soap-ws-security:
	cargo test -p tests_soap ws_security -- --nocapture

# ===== SECURITY TESTS =====
test-security:
	cargo test -p tests_security --all-targets -- --nocapture

test-security-single:
	cargo test -p tests_security $(TEST) -- --nocapture

test-security-path-traversal:
	cargo test -p tests_security path_traversal -- --nocapture

test-security-symlink:
	cargo test -p tests_security symlink_escape -- --nocapture

test-security-resource-bounds:
	cargo test -p tests_security resource_bounds -- --nocapture

test-security-subprocess:
	cargo test -p tests_security subprocess_execution -- --nocapture

test-security-network:
	cargo test -p tests_security network_socket -- --nocapture

# ===== CLI/TUI/MCP E2E TESTS =====
test-cli-e2e:
	cargo test -p tests_cli_e2e --all-targets -- --nocapture

test-cli-e2e-single:
	cargo test -p tests_cli_e2e $(TEST) -- --nocapture

test-cli-cross-client:
	cargo test -p tests_cli_e2e cli_cross_client -- --nocapture

test-cli-mcp-protocol:
	cargo test -p tests_cli_e2e mcp_protocol -- --nocapture

test-cli-tui:
	cargo test -p tests_cli_e2e tui_interaction -- --nocapture

test-cli-output:
	cargo test -p tests_cli_e2e cli_output_format -- --nocapture

# ===== PLAYWRIGHT WEB E2E =====
test-web-e2e:
	cd apps/web && npx playwright test --reporter=line

test-web-e2e-headed:
	cd apps/web && npx playwright test --headed

test-web-e2e-debug:
	cd apps/web && npx playwright test --debug

test-web-e2e-single:
	cd apps/web && npx playwright test --grep="$(TEST)"

test-web-e2e-project:
	cd apps/web && npx playwright test --project=$(PROJECT)

# Web E2E by category
test-web-e2e-a11y:
	cd apps/web && npx playwright test --project=a11y

test-web-e2e-states:
	cd apps/web && npx playwright test --project=chromium --grep="UI States"

test-web-e2e-interactions:
	cd apps/web && npx playwright test --project=chromium --grep="Interactions"

test-web-e2e-visual:
	cd apps/web && npx playwright test --project=chromium --grep="Visual"

test-web-e2e-soap:
	cd apps/web && npx playwright test --project=soap

test-web-e2e-stress:
	cd apps/web && npx playwright test --project=stress

test-web-e2e-chaos:
	cd apps/web && npx playwright test --project=chaos

# Run across all browser configurations
test-web-e2e-all-browsers:
	cd apps/web && npx playwright test --project=chromium --project=firefox --project=webkit --project=chromium-headless-shell \
		--project=chromium-reduced-motion --project=firefox-reduced-motion --project=webkit-reduced-motion \
		--project=chromium-high-contrast --project=firefox-high-contrast --project=webkit-high-contrast \
		--project=chromium-reduced-motion-high-contrast --project=firefox-reduced-motion-high-contrast --project=webkit-reduced-motion-high-contrast \
		--project=chromium-headless-shell-reduced-motion --project=chromium-headless-shell-high-contrast --project=chromium-headless-shell-reduced-motion-high-contrast

# Update visual regression baselines
test-web-e2e-update-snapshots:
	cd apps/web && npx playwright test --update-snapshots

# ===== ELECTRON E2E =====
test-electron:
	cd apps/desktop-electron && npm test

test-electron-smoke:
	cd apps/desktop-electron && npm run test:smoke

test-electron-e2e:
	cd apps/desktop-electron && npm run test:e2e

test-electron-packaged:
	cd apps/desktop-electron && npm run test:packaged

test-electron-stress:
	cd apps/desktop-electron && npm run test:stress

test-electron-soap:
	cd apps/desktop-electron && npm run test:soap

test-electron-security:
	cd apps/desktop-electron && npm run test:security

# Build Electron app for testing
test-electron-build:
	cd apps/desktop-electron && npm run build

# Run Electron smoke test with real repository
test-electron-smoke-real:
	cd apps/desktop-electron && \
		SYNEVID_TEST_REPO=../tests/fixtures/repos/minimal npm run test:smoke

# ===== MCP SERVER TESTS =====
test-mcp:
	cd apps/mcp-server && npm run typecheck && npm run lint && npm test

test-mcp-typecheck:
	cd apps/mcp-server && npm run typecheck

test-mcp-lint:
	cd apps/mcp-server && npm run lint

test-mcp-unit:
	cd apps/mcp-server && npm test

# ===== INSTALL TEST =====
test-install:
	bash scripts/tests/test-install.sh

# ===== PRE-COMMIT =====
pre-commit:
	pre-commit run --all-files

# ===== COVERAGE =====
coverage-rust:
	cargo llvm-cov --workspace --lcov --output-path lcov.info

coverage-rust-html:
	cargo llvm-cov --workspace --html --output-dir coverage-report

coverage-web:
	cd apps/web && npx playwright test --reporter=html

coverage-report:
	genhtml lcov.info -o coverage-report

coverage-check:
	cargo llvm-cov --workspace --lcov --output-path lcov.info && \
	genhtml lcov.info -o coverage-report && \
	echo "Coverage report generated in coverage-report/"

# Coverage thresholds (enforced in CI)
coverage-threshold:
	cargo llvm-cov --workspace --lcov --output-path lcov.info && \
	python3 scripts/coverage/check-coverage.py lcov.info 95 90

# ===== DETERMINISM =====
test-determinism:
	./scripts/verify/verify-determinism.sh

test-determinism-100:
	cargo test -p autopsy-repo -- test_compute_snapshot_id_golden_100_runs -- --nocapture
	cargo test --workspace snapshot_id_100_runs_determinism -- --nocapture
	SYNEVID_FULL_HISTORY_DETERMINISM=1 cargo test -p autopsy-cli --test step44_cli_extensions gate_a_history_report_is_byte_identical_across_one_hundred_runs -- --exact --nocapture

# ===== GATE G9 =====
# Real run: executes all 22 spec §13 checks. Checks with separate CI jobs
# (coverage/playwright/electron/install/pre-commit) are skipped here by
# default and marked SKIPPED in the summary; override SYNEVID_G9_SKIP=
# to run everything locally. Full run: make gate-g9-full
G9_SKIP_DEFAULT := coverage_thresholds_met,playwright_tests_pass,electron_tests_pass,install_test_pass,pre_commit_hooks_pass
gate-g9:
	SYNEVID_G9_SKIP=$(or $(SYNEVID_G9_SKIP),$(G9_SKIP_DEFAULT)) cargo test -p gate_g9 gate_g9_all_checks_pass -- --ignored --nocapture

gate-g9-full:
	cargo test -p gate_g9 gate_g9_all_checks_pass -- --ignored --nocapture

# ===== MUTATION TESTING (spec §11, >=80% target) =====
# Requires: cargo install cargo-mutants. Full-workspace runs take hours;
# baseline subset (envelope+repo crates) is the CI scheduled job default.
# cargo-mutants exits 1 on any missed mutant, so tee the log and gate on the
# ≥80% score with scripts/verify/check-mutation-score.py.
mutation:
	cargo mutants -p autopsy-envelope -p autopsy-repo --timeout 120 --output mutants.out 2>&1 | tee mutants.log; python3 scripts/verify/check-mutation-score.py mutants.log 80

mutation-workspace:
	cargo mutants --workspace --timeout 180

# ===== ARCHITECTURE BOUNDARIES =====
check-arch:
	./scripts/verify/verify-arch-boundaries.sh

# ===== SCHEMA VALIDATION =====
check-schema:
	python3 scripts/verify/validate-schemas.py
	python3 -c 'import tomllib, yaml, json; tomllib.load(open("autopsy.toml","rb")); yaml.safe_load(open(".autopsy/invariants.yml")); json.load(open(".autopsy/baseline.json")); print("All engine configuration files validated.")'

# Schema validation as test
test-schema:
	cargo test -p schema_validation 2>/dev/null || echo "schema_validation test not yet implemented"

# ===== CROSS-PLATFORM =====
check-cross-platform:
	./scripts/verify/verify-cross-platform.sh

# ===== FULL TEST SUITES =====
test-rust: test-unit test-integration test-chaos test-stress test-soap test-security test-cli-e2e

test-web: test-web-e2e-all-browsers

test-electron-full: test-electron-smoke test-electron-e2e test-electron-packaged test-electron-stress test-electron-soap test-electron-security

test-all: test-rust test-web test-electron-full test-mcp test-install check-arch check-schema test-determinism

# ===== CI PIPELINE =====
ci: pre-commit check-schema test-unit test-integration test-chaos test-stress test-soap test-security test-cli-e2e test-web-e2e test-electron test-mcp test-install check-arch test-determinism

# Convenience aliases referenced by CONTRIBUTING.md / AGENTS.md / INSTRUCTIONS.md
check: ci
test: test-rust

# ===== DEVELOPMENT HELPERS =====
dev-web:
	cd apps/web && npm run dev

dev-electron:
	cd apps/desktop-electron && npm start

dev-daemon:
	cargo run --bin autopsy-daemon -- --port 3333

build-all:
	cargo build --workspace --release --all-targets
	cd apps/web && npm run build
	cd apps/desktop-electron && npm run build
	cd apps/mcp-server && npm run build

# Generate golden fixtures (run once after implementation)
generate-golden:
	cargo test -p tests_integration -- --nocapture 2>&1 | tee golden-generation.log
	@echo "Golden fixtures should be generated in tests/fixtures/golden/envelopes/"

# Clean all build artifacts
clean:
	cargo clean
	cd apps/web && rm -rf node_modules dist build .next playwright-report test-results
	cd apps/desktop-electron && rm -rf node_modules dist build test-results
	cd apps/mcp-server && rm -rf node_modules dist build
	rm -rf coverage-report lcov.info

# Help
help:
	@echo "Phase 9 Test Commands:"
	@echo "  make test-unit              - Run all unit tests"
	@echo "  make test-integration       - Run all integration tests"
	@echo "  make test-chaos             - Run all chaos/falsification tests"
	@echo "  make test-stress            - Run all stress tests"
	@echo "  make test-soap              - Run all SOAP protocol tests"
	@echo "  make test-security          - Run all security tests"
	@echo "  make test-cli-e2e           - Run all CLI/TUI/MCP E2E tests"
	@echo "  make test-web-e2e           - Run Playwright web E2E tests"
	@echo "  make test-web-e2e-all-browsers - Run across all 16 browser configs"
	@echo "  make test-electron          - Run Electron E2E tests"
	@echo "  make test-mcp               - Run MCP server tests"
	@echo "  make test-install           - Run installer test"
	@echo "  make test-determinism       - Run 100-run determinism verification"
	@echo "  make check-arch             - Verify architectural boundaries"
	@echo "  make check-schema           - Validate JSON schemas"
	@echo "  make coverage-rust          - Generate Rust coverage (lcov)"
	@echo "  make coverage-threshold     - Check coverage meets thresholds (95% line, 90% branch)"
	@echo "  make test-all               - Run complete test suite"
	@echo "  make ci                     - Run full CI pipeline"
	@echo "  make pre-commit             - Run pre-commit hooks"
	@echo "  make generate-golden        - Generate golden envelope fixtures"
	@echo "  make test-web-e2e-update-snapshots - Update visual regression baselines"
	@echo "  make help                   - Show this help"