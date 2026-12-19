# Evidence 140 — Phase 12 Release, Installation, Upgrade, and Operations Close-Out

**Date**: 2026-12-20
**Gate**: `G12(file)/G10(Master) Release`
**Spec**: `Resource/6.1 Fixing/13_PHASE_12_RELEASE_OPERATIONS.md`
**Prep Audit**: [`docs/evidence/136-phase12-prep-audit.md`](136-phase12-prep-audit.md)

## Summary of Changes

1. **Frozen CI & Release Workflows (commit `8d45069`)**
   - `scripts/release/check-version-consistency.mjs`: read-only single-version-of-truth check enforcing `v0.<milestone>.<fix>` across `.release-please-manifest.json`, `Cargo.toml`, and all 5 `apps/*/package.json` (synced to `0.8.1`).
   - `.github/release-please-config.json`: tracks all 5 `apps/*/package.json` files in `extra-files`.
   - `.github/workflows/ci.yml`: added read-only `version-consistency` job (`permissions: contents: read`).
   - `.github/workflows/release.yml`: added version-consistency gate (`P12-01`), dossier-exists & attach gate (`P12-10`), conditional `verify-artifacts.js --dir dist` check (`P12-03`), and honest Windows/macOS/Scoop/Winget trust notes (`P12-08`, `P12-09`).
   - All three workflow files remain frozen untouched after `8d45069`.

2. **DB Downgrade Refusal (`P12-06`)**
   - [`crates/autopsy-storage/src/lib.rs`](../../crates/autopsy-storage/src/lib.rs): added `LATEST_SCHEMA_VERSION = 10` and explicit refusal (`ERR-STORAGE-DOWNGRADE`) when `current_version > LATEST_SCHEMA_VERSION`, naming both DB and binary schema versions and backup/upgrade guidance without mutating the database.
   - Added `test_downgrade_refuses_newer_schema_version_without_mutation`.

3. **Safe Rollback Semantics (`P12-07`)**
   - [`scripts/release/release-rollback.sh`](../../scripts/release/release-rollback.sh): default mode is now read-only safe user rollback guidance (backup `.autopsy`, pin previous tag). Destructive GitHub Release + tag deletion requires explicit `--destroy-release --confirm-tag <tag>` (refuses with exit `2` otherwise). Fixed garbled banner.

4. **MSI Installer Smoke Leg (`P12-02`)**
   - [`apps/desktop-electron/scripts/smoke-installers.js`](../../apps/desktop-electron/scripts/smoke-installers.js): added silent MSI install (`msiexec /i <msi> /qn INSTALLDIR=...`) → launch (`smokeExecutable`) → uninstall (`msiexec /x <msi> /qn`) → removal verification in `smokeWindows()`.

5. **Installer Matrix Data Preservation (`P12-05`)**
   - [`scripts/tests/test-install.sh`](../../scripts/tests/test-install.sh): added simulated user repo + `.autopsy/state.txt`, verifying both upgrade re-run and `--uninstall` preserve user repositories and `.autopsy` data while removing owned binaries/share dir.

6. **In-App Version, Compatibility & Honest Trust Copy (`P12-08`, `P12-11`)**
   - [`apps/web/src/components/CapabilitiesModal.tsx`](../../apps/web/src/components/CapabilitiesModal.tsx): displays live runtime daemon name/version from `/api/v1/health` (or `unavailable (daemon offline)`) plus honest Windows unsigned/SmartScreen and macOS ad-hoc/not-notarized signing copy. `CodeUniverse3D.tsx` untouched.

## Verification Results (Exact Measured Outputs)

- `node scripts/release/check-version-consistency.mjs`: **exit 0** (7 manifests at `0.8.1`); `--expected v9.9.9`: **exit 1**.
- `cargo fmt -p autopsy-storage -- --check`: **exit 0**.
- `cargo clippy -p autopsy-storage --all-targets -- -D warnings`: **exit 0**.
- `cargo test -p autopsy-storage --lib`: **28 passed; 0 failed** (incl. `test_downgrade_refuses_newer_schema_version_without_mutation`).
- `node --check apps/desktop-electron/scripts/smoke-installers.js`: **exit 0**.
- `apps/web`: `npm run typecheck` **exit 0**.
- `scripts/release/release-rollback.sh v0.8.1`: **exit 0** (safe guidance); `--destroy-release` without `--confirm-tag`: **exit 2** (refused).
- `scripts/tests/test-install.sh`: **9 passed, 0 failed** (via Git Bash).

## Honest Scope Notes

- The new MSI install/launch/uninstall smoke leg in `smoke-installers.js` is syntax-checked locally; actual execution against a built `.msi` happens on the native Windows Electron packaging runner.
- `P12-10` dossier gate is live in `release.yml`; the first release tag after `8d45069` must commit `docs/evidence/<tag>-release.md` before tagging.
