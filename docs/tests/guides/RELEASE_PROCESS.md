# Release Process

Standardized release procedure for SynEvid.

---

## Versioning

**Format**: `v0.<milestone>.<fix>` (permanent v0.x.x)

| Component | Range | Increment |
|-----------|-------|-----------|
| Milestone | 1–99 | Major capability |
| Fix | 0–999 | Bugfix, test, doc |

**Examples**: `v0.6.0`, `v0.6.1`, `v0.7.0`

---

## Release Checklist

### Pre-Release

- [ ] All CI jobs passing on `main`
- [ ] Determinism verified: `./scripts/verify/verify-determinism.sh`
- [ ] Architecture boundaries verified: `./scripts/verify/verify-arch-boundaries.sh`
- [ ] Schema validation passes: `make check-schema`
- [ ] Coverage thresholds met: `make coverage-threshold`
- [ ] Cross-platform tests pass: `./scripts/verify/verify-cross-platform.sh`
- [ ] Golden fixtures regenerated: `make generate-golden`
- [ ] Evidence dossiers updated: `docs/evidence/`
- [ ] CHANGELOG.md updated
- [ ] Version bumped in `Cargo.toml` workspace

### Release Candidate

1. Create release branch: `git checkout -b release/v0.X.Y`
2. Update version in `Cargo.toml` workspace
3. Update `CHANGELOG.md` with release notes
4. Push branch, verify CI passes
5. Create GitHub Release (draft)

### Release

1. Tag: `git tag v0.X.Y`
2. Push tag: `git push origin v0.X.Y`
3. GitHub Actions builds release artifacts
4. Publish GitHub Release
5. Update `latest` pointer

---

## Version Bump

```bash
# Update workspace version
sed -i 's/version = "0.6.0"/version = "0.6.1"/' Cargo.toml

# Verify
cargo check --workspace
```

---

## Release Artifacts

| Artifact | Platform | Format |
|----------|----------|--------|
| `autopsy` | Linux x86_64 | tar.gz |
| `autopsy` | macOS x86_64 | tar.gz |
| `autopsy` | macOS aarch64 | tar.gz |
| `autopsy.exe` | Windows x86_64 | zip |
| `autopsy-daemon` | All | Same as above |
| `synevid-mcp` | All | npm package |
| `synevid-vscode` | All | VSIX |

### Build Commands

```bash
# Rust binaries
cargo build --workspace --release --bins

# MCP server
cd apps/mcp-server && npm run build

# VS Code Extension
cd apps/vscode-extension && npm run package

# Electron
cd apps/desktop-electron && npm run dist:win && npm run dist:mac && npm run dist:linux
```

---

## Artifact Verification

```bash
# Verify signatures
sha256sum autopsy-*.tar.gz > SHA256SUMS.txt
gpg --detach-sign SHA256SUMS.txt

# Verify signatures
gpg --verify SHA256SUMS.txt.sig SHA256SUMS.txt
```

---

## GitHub Release

### Create Release
1. Go to GitHub Releases → "Draft a new release"
2. Tag: `v0.X.Y`
3. Title: `SynEvid v0.X.Y`
4. Generate release notes from CHANGELOG
5. Upload artifacts
6. Mark as "Latest release"

### Release Notes Template

```markdown
## SynEvid v0.X.Y

### Highlights
- Feature X
- Bug fix Y

### Changes
#### Added
- ...

#### Changed
- ...

#### Fixed
- ...

#### Removed
- ...

### Verification
- [ ] Determinism: 100/100 runs
- [ ] Architecture boundaries: PASSED
- [ ] Schema validation: PASSED
- [ ] Cross-platform: Linux/macOS/Windows
- [ ] Coverage: ≥95% line, ≥90% branch

### Artifacts
| Artifact | SHA256 |
|----------|--------|
| autopsy-v0.X.Y-x86_64-unknown-linux-gnu.tar.gz | <hash> |
| autopsy-v0.X.Y-x86_64-apple-darwin.tar.gz | <hash> |
| autopsy-v0.X.Y-x86_64-pc-windows-msvc.zip | <hash> |
| autopsy-daemon-... | <hash> |
```

---

## Post-Release

1. Update `main` branch with version bump
2. Update `develop` branch if applicable
3. Announce on channels
3. Update documentation links if needed
4. Monitor issue tracker for regressions

---

## Rollback

If critical regression:

```bash
# Revert tag
git tag -d v0.X.Y
git push origin :refs/tags/v0.X.Y

# Revert version bump
git revert <commit>

# Rebuild previous version
git checkout v0.X.Y-1
cargo build --workspace --release
```