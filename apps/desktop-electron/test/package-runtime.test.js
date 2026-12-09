const { test } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { verifyArtifacts } = require('../scripts/verify-artifacts');
const { createSmokeRepository, validateSmokeReceipt } = require('../scripts/smoke-packaged');
const { getCargoBuildArgs, getRuntimeBinaryNames, resolveCargoExecutable } = require('../scripts/build-runtime');

const ROOT = path.resolve(__dirname, '..');

test('Phase 5 release matrix declares complete standalone runtime resources', () => {
  const pkg = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8'));
  assert.equal(pkg.version, '0.6.0');
  assert.equal(pkg.desktopName, 'SynEvid');
  assert.equal(pkg.homepage, 'https://github.com/sainibhaowal/SynEvid');
  assert.equal(pkg.author.email, 'rav.singh039@gmail.com');
  assert.match(pkg.scripts['dist:win'], /nsis portable msi/);
  assert.match(pkg.scripts['dist:mac'], /dmg zip/);
  assert.match(pkg.scripts['dist:linux'], /AppImage deb rpm/);
  const resourceTargets = pkg.build.extraResources.map((entry) => entry.to);
  assert.deepEqual(resourceTargets, ['cockpit', 'deps', 'sidecars', 'mcp-server', 'schemas', 'runtime-manifest.json']);
  assert.deepEqual(pkg.build.win.target, ['nsis', 'portable', 'msi']);
  assert.equal(pkg.build.nsis.artifactName, 'SynEvid-${version}-${os}-${arch}-setup.${ext}');
  assert.equal(pkg.build.portable.artifactName, 'SynEvid-${version}-${os}-${arch}-portable.${ext}');
  assert.equal(pkg.build.msi.artifactName, 'SynEvid-${version}-${os}-${arch}.${ext}');
  assert.equal(pkg.build.linux.syncDesktopName, true);
  assert.ok(pkg.build.files.includes('!src/.autopsy{,/**/*}'));
});
test('runtime builder selects the daemon and CLI sidecars Electron launches on each OS', () => {
  assert.deepEqual(getCargoBuildArgs(), ['build', '--release', '-p', 'autopsy-daemon', '-p', 'autopsy-cli']);
  assert.deepEqual(getRuntimeBinaryNames('win32'), { daemon: 'autopsy-daemon.exe', cli: 'autopsy.exe' });
  assert.deepEqual(getRuntimeBinaryNames('darwin'), { daemon: 'autopsy-daemon', cli: 'autopsy' });
  assert.deepEqual(getRuntimeBinaryNames('linux'), { daemon: 'autopsy-daemon', cli: 'autopsy' });
});

test('runtime builder discovers Rustup cargo when npm does not inherit its PATH', (t) => {
  const home = fs.mkdtempSync(path.join(os.tmpdir(), 'synevid-cargo-discovery-'));
  t.after(() => fs.rmSync(home, { recursive: true, force: true }));
  const rustupBin = path.join(home, '.cargo', 'bin');
  fs.mkdirSync(rustupBin, { recursive: true });
  const cargoExe = path.join(rustupBin, 'cargo.exe');
  fs.writeFileSync(cargoExe, 'fixture');
  assert.equal(resolveCargoExecutable('win32', '', home), cargoExe);
});

test('packaged smoke builds an isolated fixture and rejects incomplete receipts', (t) => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'synevid-smoke-fixture-test-'));
  t.after(() => fs.rmSync(root, { recursive: true, force: true }));
  const repository = createSmokeRepository(root);
  const fixture = fs.readFileSync(path.join(repository, 'src', 'index.ts'), 'utf8');
  assert.match(fixture, /export function calculateTax/);
  assert.match(fixture, /export function checkout/);

  const validReceipt = {
    schema_version: 1,
    status: 'PASS',
    repository_id: 'repo:test',
    snapshot_id: 'snapshot:test',
    files_scanned: 1,
    report_digest: `blake3:${'a'.repeat(64)}`,
    runtime_files_verified: 5,
    mcp_trajectory_persisted: true,
    ui_receipt_verified: true,
    missing_token_status: 401,
    invalid_token_status: 401,
    security_verification: {
      context_isolation: true,
      node_integration_disabled: true,
      sandbox: true,
      nonce_csp_verified: true,
      untrusted_navigation_blocked: true,
      popup_blocked: true,
      invalid_ipc_sender_refused: true,
    },
    desktop_controls: {
      application_menu_verified: true,
      tray_available: false,
      tray_actions_verified: false,
      tray_quit_action_verified: false,
    },
    watchdog_recovery: { state: 'RECOVERED', same_repository_restored: true },
  };
  assert.equal(validateSmokeReceipt(validReceipt, 'linux'), true);
  assert.throws(() => validateSmokeReceipt({ ...validReceipt, report_digest: 'blake3:1' }, 'linux'), /BLAKE3 digest/);
  assert.throws(() => validateSmokeReceipt({
    ...validReceipt,
    security_verification: { ...validReceipt.security_verification, invalid_ipc_sender_refused: false },
  }, 'linux'), /security checks are incomplete/);
  assert.throws(() => validateSmokeReceipt(validReceipt, 'darwin'), /tray is required/);
});

test('Phase 5 release artifact verification covers every native target', () => {
  const pkg = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8'));
  const verifier = fs.readFileSync(path.join(ROOT, 'scripts', 'verify-artifacts.js'), 'utf8');
  assert.match(pkg.scripts['verify:artifacts'], /verify-artifacts\.js/);
  assert.match(verifier, /Windows NSIS installer/);
  assert.match(verifier, /macOS disk image/);
  assert.match(verifier, /Linux AppImage/);
});

test('manual release verification is non-publishing by default and verifies free attestations', () => {
  const workflowPath = path.resolve(ROOT, '../../.github/workflows/post-merge.yml');
  if (!fs.existsSync(workflowPath)) {
    console.log('Skipping test: post-merge.yml workflow not found');
    return;
  }
  const workflow = fs.readFileSync(workflowPath, 'utf8');
  assert.match(workflow, /publish_release:[\s\S]*?default: false/);
  assert.match(workflow, /cosign verify-blob/);
  assert.match(workflow, /gh attestation verify/);
  assert.match(workflow, /inputs\.publish_release == true/);
  assert.match(workflow, /name: Verify keyless Sigstore signature/);
  assert.match(workflow, /name: Verify SLSA provenance for each release-bundle file/);
});

test('native artifact verifier rejects missing, empty, or malformed platform outputs', () => {
  const fixtures = {
    win32: ['SynEvid-0.6.0-win-x64-setup.exe', 'SynEvid-0.6.0-win-x64-portable.exe', 'SynEvid-0.6.0-win-x64.msi'],
    darwin: ['SynEvid-0.6.0-mac-arm64.dmg', 'SynEvid-0.6.0-mac-arm64.zip'],
    linux: ['SynEvid-0.6.0-linux-x64.AppImage', 'SynEvid-0.6.0-linux-x64.deb', 'SynEvid-0.6.0-linux-x64.rpm'],
  };
  const platformNames = { win32: 'Windows', darwin: 'macOS', linux: 'Linux' };
  const dist = fs.mkdtempSync(path.join(os.tmpdir(), 'synevid-artifact-verifier-'));
  try {
    for (const [platform, files] of Object.entries(fixtures)) {
      fs.rmSync(dist, { recursive: true, force: true });
      fs.mkdirSync(dist);
      for (const file of files) fs.writeFileSync(path.join(dist, file), 'artifact');
      for (const component of ['electron', 'cockpit', 'mcp']) {
        fs.writeFileSync(path.join(dist, `sbom-synevid-${component}-${platformNames[platform]}.cdx.json`), JSON.stringify({
          bomFormat: 'CycloneDX', specVersion: '1.6', components: [{ name: component }],
        }));
      }
      assert.equal(verifyArtifacts(dist, platform).platform, platform);
    }

    fs.writeFileSync(path.join(dist, 'sbom-synevid-mcp-Linux.cdx.json'), '{invalid');
    assert.throws(() => verifyArtifacts(dist, 'linux'), /invalid SBOM/);
    fs.unlinkSync(path.join(dist, 'SynEvid-0.6.0-linux-x64.rpm'));
    assert.throws(() => verifyArtifacts(dist, 'linux'), /missing target/);
  } finally {
    fs.rmSync(dist, { recursive: true, force: true });
  }
});

test('native installer smoke command is wired to the platform artifact workflow', () => {
  const pkg = JSON.parse(fs.readFileSync(path.join(ROOT, 'package.json'), 'utf8'));
  assert.equal(pkg.scripts['smoke:installers'], 'node scripts/smoke-installers.js');
  assert.equal(pkg.scripts['smoke:packaged'], 'node scripts/smoke-packaged.js');
});

test('Linux installer smoke chooses the executable file, not the package documentation directory', () => {
  const { findLinuxInstalledExecutable } = require('../scripts/linux-installed-executable');
  const files = new Map([
    ['/usr/share/doc/synevid', { isFile: () => false }],
    ['/usr/bin/synevid', { isFile: () => true }],
  ]);
  const fileSystem = { statSync: (item) => files.get(item) ?? { isFile: () => false } };
  assert.equal(
    findLinuxInstalledExecutable('/usr/share/doc/synevid\n/usr/bin/synevid\n', fileSystem),
    '/usr/bin/synevid',
  );
  assert.equal(findLinuxInstalledExecutable('/usr/share/doc/synevid\n', fileSystem), undefined);
});
