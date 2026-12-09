# SynEvid (Code Autopsy) - Production Makefile
# Usage: make <target>
# All commands are read-only except 'build', 'install', 'release'

.PHONY: help fmt clippy test test-doc build build-release check coverage bench install release clean

# Default target
help:
	@echo "SynEvid (Code Autopsy) - Production Commands"
	@echo ""
	@echo "Quality Checks (read-only):"
	@echo "  make check          - Run all quality checks (fmt, clippy, test, arch, determinism)"
	@echo "  make fmt            - Check formatting (cargo fmt --check)"
	@echo "  make clippy         - Run clippy lints"
	@echo "  make test           - Run all tests (all platforms via CI)"
	@echo "  make test-doc       - Run doc tests"
	@echo "  make coverage       - Run code coverage (requires cargo-llvm-cov)"
	@echo "  make bench          - Run performance benchmarks"
	@echo "  make arch           - Verify architecture boundaries"
	@echo "  make determinism    - Verify deterministic builds"
	@echo "  make supply-chain   - Run supply chain audit (cargo deny)"
	@echo "  make static-analysis - Run static analysis (cargo audit)"
	@echo ""
	@echo "Build (mutates target/):"
	@echo "  make build          - Debug build"
	@echo "  make build-release  - Release build (optimized)"
	@echo "  make build-all      - Build all targets"
	@echo ""
	@echo "Install/Release:"
	@echo "  make install        - Install autopsy binary to ~/.cargo/bin"
	@echo "  make release        - Build release artifacts for all platforms (requires tag)"
	@echo ""
	@echo "Maintenance:"
	@echo "  make clean          - Clean build artifacts"
	@echo "  make deps-update    - Update dependencies (cargo update)"
	@echo "  make deps-audit     - Run security audit (cargo audit)"
	@echo "  make deps-deny      - Run supply chain audit (cargo deny)"

# Quality checks (all read-only)
check: fmt clippy test arch determinism supply-chain static-analysis

fmt:
	cargo fmt --all -- --check

clippy:
	cargo clippy --workspace --tests -- -D warnings

test:
	cargo test --workspace --all-targets -- --nocapture

test-doc:
	cargo test --workspace --doc

arch:
	bash scripts/verify-arch-boundaries.sh

determinism:
	bash scripts/verify-determinism.sh

supply-chain:
	cargo deny check

static-analysis:
	cargo audit

coverage:
	bash scripts/run-coverage.sh

bench:
	bash scripts/run-benchmarks.sh

# Build targets
build:
	cargo build --workspace

build-release:
	cargo build --workspace --release

build-all:
	cargo build --workspace --all-targets --release

# Install
install:
	cargo install --path crates/autopsy-cli --locked

# Release (requires TAG variable)
# Usage: make release TAG=v0.7.0
release:
	@if [ -z "$(TAG)" ]; then echo "Usage: make release TAG=v0.7.0"; exit 1; fi
	gh workflow run release.yml -f tag=$(TAG)

# Maintenance
clean:
	cargo clean
	rm -rf dist/ coverage/ target/

deps-update:
	cargo update --workspace

deps-audit:
	cargo audit

deps-deny:
	cargo deny check

# CI simulation (run locally what CI does)
ci: fmt clippy test arch determinism supply-chain static-analysis coverage bench

# Quick check (fast)
quick-check: fmt clippy test

# Pre-commit simulation
pre-commit: fmt clippy test doc