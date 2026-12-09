# SynEvid CI/CD Integration Guide

**Version**: 1.0
**Date**: 2024-11-24
**Applies To**: GitHub Actions, GitLab CI, Azure Pipelines, Jenkins

## Overview

SynEvid integrates into CI/CD pipelines at multiple levels:
1. **Pre-commit** - Fast local checks
2. **PR Validation** - Impact/verify on changed files
3. **Merge Gate** - Full verification on merge
4. **Release** - Baseline creation + evidence
5. **Scheduled** - Regression detection

## GitHub Actions

### Minimal Setup

```yaml
# .github/workflows/synevid.yml
name: SynEvid Verification

on:
  push:
    branches: [main, develop]
  pull_request:
    branches: [main]

jobs:
  verify:
    name: SynEvid Verify
    runs-on: ubuntu-latest
    timeout-minutes: 30
    
    steps:
      - name: Checkout
        uses: actions/checkout@v4
        with:
          fetch-depth: 0  # Full history for git commands

      - name: Install Rust
        uses: dtolnay/rust-toolchain@stable
        with:
          components: rustfmt, clippy

      - name: Cache Cargo
        uses: Swatinem/rust-cache@v2

      - name: Build autopsy-cli
        run: cargo build --release -p autopsy-cli

      - name: Run SynEvid Verify
        env:
          SYNEVID_LOOPBACK_TOKEN: ${{ secrets.SYNEVID_LOOPBACK_TOKEN }}
        run: |
          ./target/release/autopsy baseline --persist --offline
          ./target/release/autopsy verify --strict --offline --format sarif > verify.sarif

      - name: Upload SARIF
        uses: github/codeql-action/upload-sarif@v2
        if: always()
        with:
          sarif_file: verify.sarif
          category: synevid-verify

      - name: Run Impact on Changes
        if: github.event_name == 'pull_request'
        run: |
          CHANGED=$(git diff --name-only origin/${{ github.base_ref }}...HEAD)
          for file in $CHANGED; do
            ./target/release/autopsy impact -s "$file" --offline --format json | jq -e '.verdict != "FAIL"' || exit 1
          done
```

### Advanced: Matrix Testing

```yaml
# .github/workflows/synevid-matrix.yml
name: SynEvid Matrix

on:
  push:
    branches: [main]
  schedule:
    - cron: '0 2 * * *'  # Daily at 2 AM

jobs:
  verify-matrix:
    name: Verify (${{ matrix.os }}, ${{ matrix.rust }})
    runs-on: ${{ matrix.os }}
    strategy:
      fail-fast: false
      matrix:
        os: [ubuntu-latest, macos-latest, windows-latest]
        rust: [stable, beta, nightly]
        include:
          - os: ubuntu-latest
            rust: stable
            features: "full"

    steps:
      - uses: actions/checkout@v4
        with: { fetch-depth: 0 }
      
      - name: Install Rust
        uses: dtolnay/rust-toolchain@${{ matrix.rust }}
        with:
          components: rustfmt, clippy
      
      - name: Cache Cargo
        uses: Swatinem/rust-cache@v2
        with:
          key: ${{ matrix.os }}-${{ matrix.rust }}
      
      - name: Build
        run: cargo build --release --workspace --all-targets --all-features
      
      - name: Test
        run: cargo test --workspace --all-targets --release -- --nocapture
      
      - name: SynEvid Verify
        if: matrix.features == 'full'
        run: |
          cargo build --release -p autopsy-cli
          ./target/release/autopsy baseline --persist --offline
          ./target/release/autopsy verify --strict --offline --format json > verify.json
          ./target/release/autopsy impact -s "src/main.rs" --offline --format json > impact.json
```

### SARIF Upload

```yaml
# Upload to GitHub Code Scanning
- name: Upload SARIF
  uses: github/codeql-action/upload-sarif@v2
  if: always()
  with:
    sarif_file: verify.sarif
    category: synevid-verify
    wait-for-processing: true
```

## GitLab CI

```yaml
# .gitlab-ci.yml
stages:
  - verify
  - test
  - build

variables:
  CARGO_TERM_COLOR: "always"
  RUST_BACKTRACE: 1

cache:
  key: "${CI_COMMIT_REF_SLUG}"
  paths:
    - .cargo/registry/
    - target/

verify:
  stage: verify
  image: rust:1.90-slim
  before_script:
    - apt-get update && apt-get install -y git sqlite3
    - cargo install cargo-binstall
    - cargo binstall autopsy-cli autopsy-daemon
  script:
    - autopsy baseline --persist --offline
    - autopsy verify --strict --offline --format sarif > verify.sarif
  artifacts:
    reports:
      sast: verify.sarif
    when: always
    expire_in: 1 week

test:
  stage: test
  script:
    - cargo test --workspace --release -- --nocapture

build:
  stage: build
  script:
    - cargo build --release --workspace
  artifacts:
    paths:
      - target/release/autopsy*
    expire_in: 1 week
```

## Azure Pipelines

```yaml
# azure-pipelines.yml
trigger:
  - main
  - develop

pool:
  vmImage: 'ubuntu-latest'

variables:
  RUST_BACKTRACE: 1

stages:
- stage: Verify
  jobs:
  - job: SynEvidVerify
    timeoutInMinutes: 30
    steps:
    - task: RustToolchain@1
      inputs:
        version: 'stable'
        components: 'rustfmt, clippy'
    
    - task: Cache@2
      inputs:
        key: 'cargo | "$(Agent.OS)" | **/Cargo.lock'
        restoreKeys: |
          cargo | "$(Agent.OS)"
        path: ~/.cargo/registry
    
    - script: |
        cargo build --release -p autopsy-cli
      displayName: 'Build autopsy-cli'
    
    - script: |
        ./target/release/autopsy baseline --persist --offline
        ./target/release/autopsy verify --strict --offline --format sarif > verify.sarif
      displayName: 'Run SynEvid Verify'
    
    - task: PublishBuildArtifacts@1
      inputs:
        pathToPublish: 'verify.sarif'
        artifactName: 'synevid-sarif'
```

## Jenkins

```groovy
// Jenkinsfile
pipeline {
    agent any
    
    tools {
        rust 'stable'
    }
    
    options {
        timeout(time: 30, unit: 'MINUTES')
    }
    
    stages {
        stage('Setup') {
            steps {
                sh 'cargo install cargo-binstall'
                sh 'cargo binstall autopsy-cli autopsy-daemon'
            }
        }
        
        stage('Verify') {
            steps {
                sh '''
                    autopsy baseline --persist --offline
                    autopsy verify --strict --offline --format sarif > verify.sarif
                '''
            }
        }
        
        stage('Test') {
            steps {
                sh 'cargo test --workspace --release -- --nocapture'
            }
        }
        
        stage('Archive') {
            steps {
                archiveArtifacts artifacts: 'verify.sarif', fingerprint: true
            }
        }
    }
    
    post {
        always {
            archiveArtifacts artifacts: 'verify.sarif', fingerprint: true
        }
    }
}
```

## Pre-commit Hooks

```yaml
# .pre-commit-config.yaml
repos:
  - repo: local
    hooks:
      - id: autopsy-verify
        name: SynEvid Verify
        entry: autopsy verify --strict --offline --format json
        language: system
        types: [python, javascript, typescript, rust, go, java, csharp]
        pass_filenames: false
        args: ["--strict", "--offline", "--format", "json"]
        require_serial: true
```

```bash
# Install
pip install pre-commit
pre-commit install
pre-commit run --all-files
```

## Automated Changelog Generation

SynEvid includes a fully automated changelog system via GitHub Actions that handles the complete workflow from commit → PR → merge → tag → release.

### How It Works

```mermaid
flowchart TD
    A[Code Commit] --> B[Push Branch]
    B --> C[Open PR]
    C --> D[CI Creates PR Entry]
    D --> E[PR Merged]
    E --> F[Auto-updates CHANGELOG.md]
    F --> G{Tag Push?}
    G -->|Yes| H[Generate Version Changelog]
    G -->|No| I[Semantic Release]
    I --> J[Auto-tag + Release]
    J --> K[Update CHANGELOG.md]
    H --> L[GitHub Release]
    L --> M[Build Artifacts]
    K --> L
```

### Automated Workflow

| Stage | Trigger | Action |
|-------|---------|--------|
| **PR Opened** | `pull_request` opened | Creates `CHANGELOG/ENTRIES/PR-<num>.md` with categorized commits |
| **PR Merged** | PR merged to `main` | Appends summary to `CHANGELOG.md`, archives entry |
| **Tag Pushed** | `git tag vX.Y.Z` + push | Generates `CHANGELOG/versions/vX.Y.Z.md`, creates GitHub Release |
| **No Tag** | PR merged, no tag | `semantic-release` auto-tags, releases, updates `CHANGELOG.md` |

### Generated Artifacts

| File | Purpose |
|------|---------|
| `CHANGELOG/ENTRIES/PR-<num>.md` | Temporary PR entry (auto-cleaned on merge) |
| `CHANGELOG.md` | Main aggregated changelog (updated on every merge) |
| `CHANGELOG/ARCHIVE/YYYY-MM-DD-merged-entries.md` | Permanent archive of merged entries |
| `CHANGELOG/versions/vX.Y.Z.md` | Version-specific changelog (created on tag) |

### Commit Convention

Use conventional commits for automatic categorization:

| Prefix | Category | Release Bump |
|--------|----------|--------------|
| `feat:` | Features | Minor |
| `fix:` | Bug Fixes | Patch |
| `perf:` | Improvements | Patch |
| `refactor:` | Refactoring | Patch |
| `docs:` | Documentation | Patch |
| `test:` | Tests | Patch |
| `chore:` / `ci:` / `build:` | Chores | None |
| `BREAKING CHANGE:` or `!` | Breaking Changes | Major |

Examples:
```bash
feat: add new authentication system
fix: resolve memory leak in parser
docs: update API documentation
refactor: simplify error handling
test: add integration tests for CLI
chore: update dependencies
ci: add Windows test matrix
BREAKING CHANGE: remove deprecated config option
feat!: new API with breaking changes
```

### Integration with SynEvid CI

Add the changelog validation to your CI:

```yaml
# .github/workflows/synevid.yml
jobs:
  changelog-validation:
    name: Validate Changelog Entry
    runs-on: ubuntu-latest
    if: github.event_name == 'pull_request'
    steps:
      - uses: actions/checkout@v4
        with:
          fetch-depth: 0
      - name: Validate PR entry format
        run: |
          if [[ -f "CHANGELOG/ENTRIES/PR-${{ github.event.pull_request.number }}.md" ]]; then
            if ! grep -q "^pr_number:" "CHANGELOG/ENTRIES/PR-${{ github.event.pull_request.number }}.md"; then
              echo "Error: PR entry missing pr_number"
              exit 1
            fi
          fi
```

### Version Embedding in Build

The version is automatically embedded into built artifacts:

```bash
# In your build script
VERSION=$(git describe --tags --always --dirty)
cargo build --release -p autopsy-cli
# Binary will embed version via build.rs or similar
```

| Artifact | Version Source |
|----------|----------------|
| Windows `.exe` | `git describe --tags` |
| Linux `.deb` / `.rpm` | `git describe --tags` |
| macOS `.dmg` / `.zip` | `git describe --tags` |
| Linux `AppImage` | `git describe --tags` |
| Docker image | `git describe --tags` |

### Manual Operations

```bash
# View pending entries
ls CHANGELOG/ENTRIES/

# View main changelog
cat CHANGELOG.md

# Manually trigger version changelog (after tag)
TAG_NAME=v0.7.0 bash .github/scripts/generate-version-changelog.sh

# Regenerate all version changelogs
for tag in $(git tag --sort=version:refname | grep '^v'); do
  TAG_NAME=$tag bash .github/scripts/generate-version-changelog.sh
done
```

### Configuration

The system is configured via:
- `.github/workflows/changelog-generator.yml` - Main workflow
- `.releaserc.json` - Semantic-release configuration
- `.github/scripts/*.sh` - Generator scripts
- `.github/workflows/ci.yml` - CI with validation

---

*Document Version: 2.0*
*Last Updated: 2026-12-07*
*Next Review: 2025-06-07*

## Custom CI Scripts

### Impact on Changed Files

```bash
#!/bin/bash
# scripts/ci-impact.sh

set -euo pipefail

# Get changed files from base branch
BASE_BRANCH="${1:-main}"
CHANGED_FILES=$(git diff --name-only "origin/${BASE_BRANCH}...HEAD" | grep -E '\.(ts|tsx|js|py|rs|go|java|cs)$' || true)

if [ -z "$CHANGED_FILES" ]; then
    echo "No relevant files changed"
    exit 0
fi

echo "Checking impact for changed files:"
echo "$CHANGED_FILES"

FAILED=0
for file in $CHANGED_FILES; do
    echo "Checking: $file"
    if ! autopsy impact -s "$file" --offline --format json | jq -e '.verdict != "FAIL"' > /dev/null; then
        echo "❌ Impact check failed for $file"
        FAILED=1
    else
        echo "✅ $file"
    fi
done

exit $FAILED
```

### Baseline in CI

```bash
#!/bin/bash
# scripts/ci-baseline.sh

set -euo pipefail

# Create baseline with persistence
autopsy baseline --persist --offline --baseline-id "ci-${GITHUB_SHA:-$(date +%s)}" \
  --format json > baseline.json

# Extract key metrics
SNAPSHOT_ID=$(jq -r '.snapshot_id' baseline.json)
FILES=$(jq -r '.files_scanned' baseline.json)
SYMBOLS=$(jq -r '.symbols_found' baseline.json)
DIGEST=$(jq -r '.blake3_digest' baseline.json)

echo "Baseline created:"
echo "  Snapshot: $SNAPSHOT_ID"
echo "  Files: $FILES"
echo "  Symbols: $SYMBOLS"
echo "  Digest: $DIGEST"

# Store for later comparison
echo "SNAPSHOT_ID=$SNAPSHOT_ID" >> $GITHUB_ENV
echo "BASELINE_DIGEST=$DIGEST" >> $GITHUB_ENV
```

## Artifact Management

### SARIF Upload

```yaml
# GitHub
- uses: github/codeql-action/upload-sarif@v2
  with:
    sarif_file: verify.sarif
    category: synevid-verify

# GitLab
artifacts:
  reports:
    sast: verify.sarif

# Azure
- task: PublishBuildArtifacts@1
  inputs:
    pathToPublish: 'verify.sarif'
    artifactName: 'synevid-sarif'
```

### Evidence Artifacts

```yaml
# Archive evidence
- name: Archive Evidence
  if: always()
  uses: actions/upload-artifact@v4
  with:
    name: synevid-evidence
    path: |
      baseline.json
      impact.json
      verify.sarif
      *.log
    retention-days: 30
```

## Performance Optimization

### Caching

```yaml
# Cargo cache
- uses: Swatinem/rust-cache@v2
  with:
    key: "${{ runner.os }}-cargo-${{ hashFiles('**/Cargo.lock') }}"
    shared: false

# Autopsy cache
- name: Cache Autopsy
  uses: actions/cache@v4
  with:
    path: |
      ~/.autopsy/cache
      target/
    key: autopsy-${{ runner.os }}-${{ hashFiles('**/Cargo.lock') }}
```

### Parallel Jobs

```yaml
jobs:
  verify:
    strategy:
      matrix:
        command: [verify, impact, diff]
    steps:
      - run: autopsy ${{ matrix.command }} --offline --format json
```

## Secrets Management

### Required Secrets

| Secret | Description | Required |
|----------|-------------|----------|
| `SYNEVID_LOOPBACK_TOKEN` | Daemon auth token | Yes (if daemon) |
| `SYNEVID_DAEMON_HOST` | Daemon hostname | If remote daemon |
| `SYNEVID_DAEMON_PORT` | Daemon port | If remote daemon |

```yaml
# GitHub Secrets
env:
  SYNEVID_LOOPBACK_TOKEN: ${{ secrets.SYNEVID_LOOPBACK_TOKEN }}
  SYNEVID_DAEMON_HOST: ${{ secrets.SYNEVID_DAEMON_HOST }}
  SYNEVID_DAEMON_PORT: ${{ secrets.SYNEVID_DAEMON_PORT }}
```

### Token Generation

```bash
# Generate token for CI
autopsy-daemon --generate-token
# Output: abc123def456...

# Store in GitHub Secrets as SYNEVID_LOOPBACK_TOKEN
```

## Troubleshooting CI

### Common Issues

| Issue | Solution |
|-------|----------|
| `daemon unavailable` | Start daemon in CI: `autopsy-daemon --no-auth &` |
| `permission denied` | `chmod +x ./target/release/autopsy` |
| `snapshot not found` | Run `autopsy baseline --persist` first |
| `offline mode failed` | Ensure `--offline` flag and no daemon needed |
| `out of memory` | Reduce parallel jobs: `--jobs 2` |

### Debug Mode

```yaml
- name: Debug Verify
  run: |
    RUST_LOG=debug autopsy verify --strict --offline --format json 2>&1 | tee verify.log
    cat verify.log
```

## Performance Benchmarks in CI

```yaml
# .github/workflows/benchmark.yml
name: Benchmarks
on:
  schedule:
    - cron: '0 3 * * 0'  # Weekly
  workflow_dispatch:

jobs:
  benchmark:
    runs-on: ubuntu-latest
    timeout-minutes: 60
    steps:
      - uses: actions/checkout@v4
        with: { fetch-depth: 0 }
      
      - name: Build Release
        run: cargo build --release -p autopsy-cli -p autopsy-daemon
      
      - name: Run Benchmarks
        run: |
          cargo run --release -p syn-bench -- \
            --repo . \
            --binary ./target/release/autopsy-daemon \
            --results-dir ./benchmarks/results
      
      - name: Upload Results
        uses: actions/upload-artifact@v4
        with:
          name: benchmark-results
          path: benchmarks/results/
```

---

*Document Version: 1.0*
*Last Updated: 2024-11-24*
*Next Review: 2025-05-24*