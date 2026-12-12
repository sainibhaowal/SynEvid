//! Fixture generation (spec §4/§5).
//!
//! Generators write into a caller-supplied destination — never into the
//! committed `tests/fixtures/repos/` tree — so tests cannot destroy
//! ground-truth fixtures. Manifests are deterministic (sorted file list,
//! no timestamps) to satisfy NFR-001 byte-identical repeatability.

pub mod generate;

pub use generate::{
    generate_all, generate_git_complex, generate_golden_envelopes, generate_minimal_fixture,
    generate_rust_lib_fixture, generate_ts_monorepo_fixture,
};
