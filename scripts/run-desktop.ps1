# SynEvid desktop launcher (PowerShell).
#
# Clears ELECTRON_RUN_AS_NODE inherited from parent shells/tools, which
# makes `require('electron')` return the Node.js path instead of the
# Electron binary (see apps/desktop-electron/scripts/start.js, which
# applies the same clearing to the child env).
$env:ELECTRON_RUN_AS_NODE = ''

$repoRoot = Split-Path -Parent $PSScriptRoot
$electronDir = Join-Path $repoRoot 'apps/desktop-electron'

Push-Location $electronDir
try {
    node scripts/start.js @args
    exit $LASTEXITCODE
} finally {
    Pop-Location
}
