# ADR-007: One production language adapter first

Status: Accepted - 2026-09-28

Accepted. Semantic depth is prioritized over superficial breadth.

*Update (2026-10-17):* the adapter set is now TypeScript/JavaScript, Python, Go,
and Rust — all behind the same `adapter-api` trait, each with conformance suites
and honest `Unknown`/`Partial` coverage states (`docs/evidence/36-tier2-agent-quality.md`).
The one-deep-first rule is unchanged: a language ships depth (stable identity,
per-edge provenance, coverage honesty) before the next begins.

*Update (2026-12-13):* the set is now eight families — TypeScript/JavaScript,
Python, Go, Rust, Java/Kotlin, C#, **C and C++** (`autopsy-adapter-c`,
`autopsy-adapter-cpp`, tree-sitter 0.23.4 grammars, conformance suites,
full CLI/git-engine wiring; evidence 133). Declared limits: `.h` headers
classify as C; C++ template/virtual resolution is name-level only. The
one-deep-first rule is unchanged.
