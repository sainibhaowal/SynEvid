# Changelog - v0.2.0 (2026-10-26)

## Phase 1: Pluggable Core Registry, Local SQLite Storage & Sub-50ms Real-Time Daemon

This release establishes the foundational architecture:

- **Pluggable Core Registry:** Dynamic analyzer/workspace/gate/layout/storage provider registration with versioned auto-migrations
- **Local SQLite Storage:** Embedded SQLite with WAL persistence, thread-safe connection pooling, and content-addressed cache with atomic write-and-rename guarantees
- **Sub-50ms Real-Time Daemon:** High-performance daemon with live event transport, ordered replay, and deterministic snapshot identity (BLAKE3)
- **WASM Plugin Policy Loader:** Optional sandboxed `.wasm` policy plugins from `.autopsy/plugins/` with deterministic execution and no filesystem/network imports