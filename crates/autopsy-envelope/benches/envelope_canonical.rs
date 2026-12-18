//! Criterion benches for the evidence-envelope hot path:
//! builder build (canonical payload + BLAKE3 digest), canonical bytes,
//! and bincode round-trip. Fixtures are representative CI-sized payloads
//! (~1k symbols), built once outside the timed loops.

use autopsy_envelope::{CoverageState, EnvelopeBuilder, Verdict};
use criterion::{criterion_group, criterion_main, Criterion};
use std::hint::black_box;

fn representative_payload(symbols: usize) -> serde_json::Value {
    let entries: Vec<serde_json::Value> = (0..symbols)
        .map(|i| {
            serde_json::json!({
                "stable_id": format!("symbol:src/module_{}.rs::fn_{i}", i % 64),
                "kind": "function",
                "file_path": format!("src/module_{}.rs", i % 64),
                "line": (i % 400) + 1,
                "column": (i % 40) + 1,
                "qualified_name": format!("module_{}::fn_{i}", i % 64),
            })
        })
        .collect();
    serde_json::json!({
        "symbols": entries,
        "edge_count": symbols * 3,
        "coverage_state": "verified",
        "snapshot_id": "snap_bench_0001",
    })
}

fn build_envelope(payload: serde_json::Value) -> autopsy_envelope::EvidenceEnvelope {
    EnvelopeBuilder::new("op_bench".to_string(), "0.7.2".to_string())
        .repository_id("repo_bench".to_string())
        .canonical_path("src/lib.rs".to_string())
        .snapshot_id("snap_bench_0001".to_string())
        .verdict(Verdict::Pass)
        .coverage_state(CoverageState::Verified)
        .payload(payload)
        .build()
        .expect("bench envelope must build")
}

fn bench_envelope(c: &mut Criterion) {
    let payload = representative_payload(1_000);
    let envelope = build_envelope(payload.clone());

    let mut group = c.benchmark_group("envelope");
    group.bench_function("build_with_digest", |b| {
        b.iter(|| {
            let env = build_envelope(black_box(payload.clone()));
            black_box(env.blake3_digest)
        });
    });
    group.bench_function("canonical_bytes", |b| {
        b.iter(|| black_box(envelope.canonical_bytes().expect("canonical bytes")));
    });
    // NOTE: no bincode round-trip bench — EvidenceEnvelope::to_bytes()
    // (bincode over a flattened serde_json::Value payload) fails with
    // "Bincode can only encode sequences and maps that have a knowable size
    // ahead of time" for representative payloads. Surfaced by this bench;
    // fixing that serialization wart is tracked separately, not hidden here.
    group.finish();
}

criterion_group!(benches, bench_envelope);
criterion_main!(benches);
