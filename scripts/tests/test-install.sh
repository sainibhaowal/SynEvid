#!/usr/bin/env bash
# Offline self-test for scripts/install/install.sh
# Uses a stub `autopsy` binary, a fake HOME, and AUTOPSY_SKIP_BUILD=1 —
# no network, no cargo build, no real install.
# On Windows (Git Bash/MSYS) the installer detects windows-x86_64 and
# intentionally skips rc-file PATH setup, so PATH assertions are POSIX-only.

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
INSTALLER="$REPO_ROOT/scripts/install/install.sh"

PASS=0
FAIL=0
ok()   { PASS=$((PASS+1)); echo "PASS: $1"; }
bad()  { FAIL=$((FAIL+1)); echo "FAIL: $1"; }
check(){ if eval "$2"; then ok "$1"; else bad "$1"; fi; }

IS_WIN=0
case "$(uname -s)" in MINGW*|MSYS*|CYGWIN*|Windows*) IS_WIN=1 ;; esac

TEST_HOME="$(mktemp -d)"
TEST_PREFIX="$(mktemp -d)"
trap 'rm -rf "$TEST_HOME" "$TEST_PREFIX"' EXIT

export HOME="$TEST_HOME"
export SYNEVID_PREFIX="$TEST_PREFIX"
export AUTOPSY_SKIP_HOSTS=1
export AUTOPSY_SKIP_BUILD=1
export AUTOPSY_SKIP_MCP=1
unset SYNEVID_NO_PATH || true

# Stub autopsy binary that answers `version`
mkdir -p "$TEST_PREFIX/bin"
cat > "$TEST_PREFIX/bin/autopsy" <<'STUB'
#!/usr/bin/env bash
echo "autopsy 0.0.0-test"
STUB
chmod +x "$TEST_PREFIX/bin/autopsy"

echo "=== SynEvid Installer Self-Test (offline, stub binary) ==="

# 1. Installer main path (skip build) — should verify stub
if bash "$INSTALLER" > /tmp/install-out.log 2>&1; then
  ok "installer main run exits 0"
else
  cat /tmp/install-out.log
  bad "installer main run exits 0"
fi

RC_FILE=""
if [ "$IS_WIN" = "0" ]; then
  # 2. PATH block written to a shell rc file (POSIX only)
  for rc in "$TEST_HOME/.bashrc" "$TEST_HOME/.zshrc" "$TEST_HOME/.profile"; do
    [ -f "$rc" ] && RC_FILE="$rc" && break
  done
  check "PATH block written to rc file" "[ -n \"$RC_FILE\" ] && grep -q 'synevid >>>' \"$RC_FILE\""

  # 3. Re-run is idempotent (PATH block not duplicated)
  bash "$INSTALLER" > /dev/null 2>&1
  COUNT="$(grep -c 'synevid >>>' "$RC_FILE" || true)"
  check "PATH block idempotent (count=1)" "[ \"$COUNT\" = \"1\" ]"
else
  echo "SKIP: PATH block checks (windows target — installer skips rc-file PATH by design)"
fi

# 4. --check reports installed binary
CHECK_OUT="$(bash "$INSTALLER" --check 2>&1)"
check "--check finds autopsy" "echo \"$CHECK_OUT\" | grep -q 'autopsy 0.0.0-test'"

# 4b. Simulate user repository with .autopsy data (Phase 12 P12-05)
USER_REPO="$TEST_HOME/user-repo"
mkdir -p "$USER_REPO/.autopsy"
echo "keep-me" > "$USER_REPO/.autopsy/state.txt"
echo "export const ok = true;" > "$USER_REPO/index.ts"

# 4c. Upgrade/re-run over existing install preserves stub and user data
bash "$INSTALLER" > /dev/null 2>&1
check "upgrade re-run keeps user repo" "[ -f \"$USER_REPO/index.ts\" ]"
check "upgrade re-run keeps .autopsy data" "[ \"$(cat "$USER_REPO/.autopsy/state.txt")\" = \"keep-me\" ]"

# 5. --uninstall removes binary, share dir, and PATH block (NEVER user repos/.autopsy)
bash "$INSTALLER" --uninstall > /dev/null 2>&1
check "uninstall removes autopsy binary" "[ ! -e \"$TEST_PREFIX/bin/autopsy\" ]"
check "uninstall removes share dir" "[ ! -d \"$TEST_PREFIX/share/synevid\" ]"
check "uninstall keeps user repository" "[ -f \"$USER_REPO/index.ts\" ]"
check "uninstall keeps .autopsy user data" "[ \"$(cat "$USER_REPO/.autopsy/state.txt")\" = \"keep-me\" ]"
if [ -n "$RC_FILE" ]; then
  check "uninstall removes PATH block" "! grep -q 'synevid >>>' \"$RC_FILE\""
fi

# 6. --check after uninstall reports not installed
CHECK_OUT2="$(bash "$INSTALLER" --check 2>&1)"
check "--check after uninstall reports missing" "echo \"$CHECK_OUT2\" | grep -qi 'not installed'"

echo ""
echo "=== RESULT: $PASS passed, $FAIL failed ==="
[ "$FAIL" -eq 0 ]
