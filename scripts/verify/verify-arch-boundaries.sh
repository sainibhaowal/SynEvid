#!/usr/bin/env bash
set -euo pipefail

# Invariant 1: Core crates (crates/*) must NEVER declare LLM, networking, or presentation/MCP dependencies.
echo "Verifying architectural dependency boundaries across core crates..."

FORBIDDEN_DEPS="openai|anthropic|gemini|llm|mcp-server|synevid-lsp|langchain|reqwest|hyper|tokio-net|curl|socket2|tokio-tungstenite|ureq|surf"

for cargo_file in crates/*/Cargo.toml experimental/*/Cargo.toml; do
    if [ -f "$cargo_file" ]; then
        if grep -E -i "($FORBIDDEN_DEPS)" "$cargo_file" >/dev/null; then
            echo "ERROR: Architectural dependency boundary violated in $cargo_file!"
            echo "Core and experimental crates must never depend on external LLM services, networking, or presentation servers."
            exit 1
        fi
    fi
done

# Invariant 2: Zero Code Execution (FR-026) - Production core crates must never
# spawn sub-processes or run compilers. Test fixtures are intentionally allowed
# to invoke local tools to construct real repositories; they are not shipped
# analyzer code and are excluded from this production-source scan.
echo "Verifying Zero Code Execution invariant (no sub-process execution in core crates)..."
FORBIDDEN_EXEC_CALLS="std::process::Command|process::Command|libc::exec|libc::fork"
if grep -rnE --include='*.rs' --exclude='tests.rs' --exclude-dir='tests' "($FORBIDDEN_EXEC_CALLS)" crates/ experimental/ >/dev/null; then
    echo "ERROR: Zero Code Execution invariant violated! Detected process execution in core or experimental crates:"
    grep -rnE --include='*.rs' --exclude='tests.rs' --exclude-dir='tests' "($FORBIDDEN_EXEC_CALLS)" crates/ experimental/
    exit 1
fi

# Invariant 3: Zero Network Socket Execution (offline boundary, INV-SANDBOX-001..004) - Core crates must never open network sockets.
# Like invariant 2, test code is excluded: loopback fakes in integration
# tests and #[cfg(test)] inline modules legitimately bind ephemeral ports.
# Production code after a #[cfg(test)] marker in the same file is treated
# as test code (inline test modules conventionally sit at end of file).
echo "Verifying Zero Network Socket Execution invariant..."
FORBIDDEN_NET_CALLS="std::net::TcpStream|std::net::UdpSocket|std::net::TcpListener"
NET_VIOLATIONS=$(find crates experimental -name '*.rs' -not -path '*/tests/*' -print0 | while IFS= read -r -d '' f; do
    awk -v file="$f" '/#\[cfg\(test\)\]/ {intest=1} !intest && /std::net::TcpStream|std::net::UdpSocket|std::net::TcpListener/ {print file ":" FNR ": " $0}' "$f"
done)
if [ -n "$NET_VIOLATIONS" ]; then
    echo "ERROR: Zero Network Socket invariant violated! Detected socket usage in core or experimental crates:"
    echo "$NET_VIOLATIONS"
    exit 1
fi

echo "Architectural boundary verification PASSED: Core crates remain clean, offline, and deterministic."
