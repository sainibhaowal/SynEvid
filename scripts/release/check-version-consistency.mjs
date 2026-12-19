#!/usr/bin/env node
/**
 * Phase 12 (P12-01) — Single release version of truth check.
 *
 * Verifies that:
 *   1. `.release-please-manifest.json` (`.`) satisfies the permanent v0.<milestone>.<fix> invariant.
 *   2. `Cargo.toml` workspace version matches `.release-please-manifest.json`.
 *   3. Every `apps/<app>/package.json` version matches `.release-please-manifest.json`.
 *   4. If `--expected <version>` is provided (leading `v` optional), all match it.
 *
 * Strictly read-only (safe for CI checking).
 */

import fs from 'node:fs';
import path from 'node:path';

const ZERO_MAJOR_RE = /^0\.[1-9]\d?\.\d{1,3}$/;

function parseArgs(argv) {
  let expected = null;
  for (let i = 0; i < argv.length; i += 1) {
    if (argv[i] === '--expected' && argv[i + 1]) {
      expected = argv[i + 1].replace(/^v/, '').trim();
      i += 1;
    }
  }
  return { expected };
}

function readCargoWorkspaceVersion(cargoPath) {
  const text = fs.readFileSync(cargoPath, 'utf8');
  const lines = text.split(/\r?\n/);
  let inWorkspacePkg = false;
  for (const line of lines) {
    const trimmed = line.trim();
    if (trimmed.startsWith('[')) {
      inWorkspacePkg = trimmed === '[workspace.package]';
      continue;
    }
    if (inWorkspacePkg) {
      const m = trimmed.match(/^version\s*=\s*"([^"]+)"/);
      if (m) return m[1];
    }
  }
  throw new Error(`Could not find [workspace.package] version in ${cargoPath}`);
}

const repoRoot = process.cwd();
const { expected } = parseArgs(process.argv.slice(2));
const errors = [];

const manifestPath = path.join(repoRoot, '.release-please-manifest.json');
const manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
const truth = String(manifest['.'] ?? '').trim();

if (!ZERO_MAJOR_RE.test(truth)) {
  errors.push(
    `.release-please-manifest.json version '${truth}' violates permanent v0.<milestone>.<fix> format`,
  );
}

if (expected !== null && truth !== expected) {
  errors.push(
    `.release-please-manifest.json has '${truth}', expected '${expected}'`,
  );
}

const entries = [
  { file: '.release-please-manifest.json', version: truth },
  {
    file: 'Cargo.toml',
    version: readCargoWorkspaceVersion(path.join(repoRoot, 'Cargo.toml')),
  },
];

const appsDir = path.join(repoRoot, 'apps');
if (fs.existsSync(appsDir)) {
  const dirs = fs
    .readdirSync(appsDir, { withFileTypes: true })
    .filter((d) => d.isDirectory())
    .map((d) => d.name)
    .sort();
  for (const dir of dirs) {
    const pkgPath = path.join(appsDir, dir, 'package.json');
    if (!fs.existsSync(pkgPath)) continue;
    const pkg = JSON.parse(fs.readFileSync(pkgPath, 'utf8'));
    entries.push({
      file: `apps/${dir}/package.json`,
      version: String(pkg.version ?? '').trim(),
    });
  }
}

for (const entry of entries) {
  if (!ZERO_MAJOR_RE.test(entry.version)) {
    errors.push(
      `${entry.file} version '${entry.version}' violates permanent v0.<milestone>.<fix> format`,
    );
  }
  if (entry.version !== truth) {
    errors.push(
      `${entry.file} has '${entry.version}', expected '${truth}' (from .release-please-manifest.json)`,
    );
  }
}

if (errors.length > 0) {
  console.error('VERSION CONSISTENCY CHECK FAILED:');
  for (const err of errors) {
    console.error(`  - ${err}`);
  }
  process.exit(1);
}

console.log(`VERSION CONSISTENCY OK (${entries.length} manifests at ${truth}):`);
for (const entry of entries) {
  console.log(`  - ${entry.file}: ${entry.version}`);
}
