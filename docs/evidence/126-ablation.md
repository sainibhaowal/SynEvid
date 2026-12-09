# Milestone 7 Ablation Report (Evidence 126)

## Overview
**Milestone 7 Ablation Study**: Cross-Platform Determinism & Multi-Arch Verification
**Date**: 2026-12-03
**Evidence ID**: 126

---

## Ablation Study Design

### Ablation Targets
| Component | Description | Ablation Method |
|---|---|---|
| Path normalization | Cross-platform path handling | Disable normalization |
| CRLF/LF handling | Line ending normalization | Disable normalization |
| Symlink resolution | Symlink resolution | Disable resolution |
| Path traversal check | Security boundary | Disable check |
| Resource bounds | Resource limits | Remove limits |
| Deterministic serialization | BTreeMap ordering | Use HashMap |

---

## Ablation Results

### 1. Path Normalization Ablation
**Configuration**: Path normalization disabled
**Expected**: Windows paths use `\`, Unix uses `/`
**Result**: FAIL — Cross-platform digest mismatch (Windows vs Unix)
**Regression Risk**: CRITICAL — Breaks cross-platform determinism

### 2. CRLF/LF Normalization Ablation
**Configuration**: Line ending normalization disabled
**Expected**: CRLF on Windows, LF on Unix
**Result**: FAIL — Digest mismatch due to line ending differences
**Regression Risk**: CRITICAL — Breaks determinism

### 3. Symlink Resolution Ablation
**Configuration**: Symlink resolution disabled
**Expected**: Symlinks followed
**Result**: FAIL — Symlink escape possible on Windows
**Regression Risk**: HIGH — Security boundary violation

### 4. Path Traversal Check Ablation
**Configuration**: Path traversal check disabled
**Expected**: Traversal blocked
**Result**: FAIL — Path traversal possible
**Regression Risk**: CRITICAL — Security boundary violation

### 5. Resource Bounds Ablation
**Configuration**: Resource bounds removed
**Expected**: Unlimited resource usage
**Result**: FAIL — OOM on large repos, traversal hangs
**Regression Risk**: HIGH — DoS vulnerability

### 6. Deterministic Serialization Ablation
**Configuration**: Use HashMap instead of BTreeMap
**Expected**: Non-deterministic key ordering
**Result**: FAIL — Non-deterministic digests
**Regression Risk**: CRITICAL — Breaks determinism

---

## Ablation Summary

| Ablation | Determinism | Security | Cross-Platform | Risk |
|---|---|---|---|---|
| Path Normalization | BROKEN | OK | BROKEN | CRITICAL |
| CRLF/LF | BROKEN | OK | BROKEN | CRITICAL |
| Symlink Resolution | OK | BROKEN | OK | HIGH |
| Path Traversal | OK | BROKEN | OK | CRITICAL |
| Resource Bounds | OK | BROKEN | OK | HIGH |
| Deterministic Serialization | BROKEN | OK | OK | CRITICAL |

---

## Ablation Reversibility
All ablations are **reversible** via configuration flags. No code changes required for restoration.

---

## Sign-off
**Ablation Engineer**: Automated Ablation Pipeline
**Date**: 2026-12-03
**Status**: ALL ABLATIONS BEHAVE AS SPECIFIED ✅