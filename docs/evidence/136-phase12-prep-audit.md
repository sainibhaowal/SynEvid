# Evidence 136 — Phase 12 Prep Audit (Release, Installation, Upgrade, Operations)

**Date:** 2026-12-13
**Spec:** `Resource/6.1 Fixing/13_PHASE_12_RELEASE_OPERATIONS.md` (rewritten production-grade)
**Type:** documentation prep only — no code changed in this audit.
**Trees:** local `ef41c85` + uncommitted parallel work; release machinery verified on
`origin/main` (664be30 lineage, currently ahead at 0.7.5) where noted.

---

## 1. Machinery that is real (verified)

- **Release automation:** release-please manifest `{".": "0.7.5"}` (origin/main),
  config at `.github/release-please-config.json`, Cargo `# x-release-please-version`.
  GitHub releases reached v0.7.5 line. CHANGELOG generated per release.
- **Tag pipeline:** `release.yml` jobs `build-linux`, `build-windows`, `build-macos`,
  `build-macos-universal`, `publish-release`, `rollback`; triggers tag push + dispatch.
- **Integrity stack:** `generate-checksums.sh` (SHA256SUMS), `generate-sbom.sh`
  (CycloneDX), `sign-artifacts.sh` (cosign keyless, Sigstore/Fulcio via OIDC),
  `generate-provenance.sh` (SLSA attestations; `id-token: write`/`attestations: write`),
  signature+SBOM bundling in publish job.
- **Electron packaging:** electron-builder targets win nsis/portable/msi, macOS
  DMG/ZIP (+universal job), Linux via `build-appimage.sh`/`build-linux-packages.sh`;
  deterministic runtime contents manifest (`runtime-manifest.js`) verified against
  bytes by packaged smoke (`smoke-packaged.js`, `verify-artifacts.js`).
- **Installer:** `scripts/install/install.sh` per-user, checksum-fatal download,
  source fallback, managed PATH, backup-first host wiring, `--update/--musl/--check/
  --uninstall`; offline suite `scripts/tests/test-install.sh`; Windows `install.ps1`.
- **Migrations:** sequential in-place storage migrations (002..008+, incl. 008
  evidence-backed findings), `schema_migrations` ledger, `ERR-STORAGE-102` recovery.
- **Extra channels:** Scoop + Winget manifest generation inside `release.yml`.

## 2. Gaps handed to implementation (spec §2.2)

| # | Gap | Proof |
|---|---|---|
| G-1 | Version divergence: manifest covers root only; npm apps at 0.6.0, web-inspector 0.1.0 vs Cargo 0.7.5; Electron artifact names embed npm version | `.release-please-manifest.json`, `apps/*/package.json`, `artifactName` |
| G-2 | Three undocumented version identities: release vs `ANALYZER_VERSION="0.1.0"` (`autopsy-cli/src/lib.rs:83`, stamped in receipts `:463`) vs `Schema Version: 0.0.1` (`:4871`) | source reads |
| G-3 | MSI built+verified but never install-smoked | evidence lineage in traceability P5 rows |
| G-4 | `release-rollback.sh` deletes release **and tag**; banner garbled (`echo "dY", …` :13) | script head read |
| G-5 | macOS: ad-hoc `codesign --sign -` only; no notarization — trust copy must not claim Gatekeeper | `release.yml` codesign step, no notarization step |
| G-6 | Scoop/Winget manifests generated; submission/publication receipts not in tree | `release.yml` manifest steps |
| G-7 | Downgrade (old binary vs newer DB) undefined/untested; migrations forward-only | `run_migrations` forward-only; no downgrade test |
| G-8 | No publish-time check that the version's evidence dossier exists before attaching release | `publish-release` job steps |

## 3. Decisions encoded in the rewritten spec

1. **Version truth (§4):** release-please root → Cargo is the source; npm alignment via
   expanded manifest coverage or publish-time stamp (Slice 0 chooses, CI verifies).
   `ANALYZER_VERSION`/`Schema Version` are format identities — documented as such,
   values frozen (digest safety).
2. **Rollback split (§7):** user rollback = install previous + backup guidance;
   tag/release destruction = separate confirmed maintainer operation.
3. **Downgrade defined (§7/P12-06):** refuse-with-backup, tested both directions.
4. **Trust honesty (§6):** unsigned Windows ≠ untrusted download (cosign identity
   stated precisely); macOS ad-hoc ≠ notarized.
5. **Evidence gate (§9/P12-10):** publish fails without dossier — proven negative once.

## 4. Verification of this prep

Every citation grepped/read this session (no fabricated refs); Slice 0 re-verifies
against origin/main before edits. Docs changed: Phase 12 spec, this evidence,
`docs/evidence/README.md` (row 136), `docs/requirements/TRACEABILITY.md` (P12 rows),
`Resource/.../19_CURRENT_FINDINGS_REGISTER.md` (F-016..F-018). No code/tests/schemas changed.
