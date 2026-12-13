//! Coverage-gap tests for `autopsy-envelope` (llvm-cov: crate 67.25%
//! before this batch): builder setters and hard-boundary matrix, helper
//! constructors, verdict/coverage vocabularies, verify_envelope failure
//! modes, bincode limits, and the custom timestamp serde modules.

use autopsy_envelope::helpers;
use autopsy_envelope::{verify_envelope, CoverageState, EnvelopeBuilder, EnvelopeError, Verdict};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

fn base() -> EnvelopeBuilder {
    EnvelopeBuilder::new("op-1".to_string(), "0.6.0".to_string())
}

#[test]
fn builder_setters_and_generated_operation_id() {
    let env = base()
        .repository_id("repo-1".to_string())
        .canonical_path("/tmp/repo".to_string())
        .snapshot_id("snap-1".to_string())
        .session_id("sess-1".to_string())
        .workflow_id("wf-1".to_string())
        .event_seq(42)
        .verdict(Verdict::Pass)
        .coverage_state(CoverageState::Verified)
        .warning("w1".to_string())
        .warning("w2".to_string())
        .latency_ms(12.5)
        .payload(serde_json::json!({"answer": 42}))
        .adapter_version("typescript".to_string(), "1.2.3".to_string())
        .build()
        .expect("full builder chain builds");
    assert_eq!(env.operation_id, "op-1");
    assert_eq!(env.repository_id.as_deref(), Some("repo-1"));
    assert_eq!(env.canonical_path.as_deref(), Some("/tmp/repo"));
    assert_eq!(env.snapshot_id.as_deref(), Some("snap-1"));
    assert_eq!(env.session_id.as_deref(), Some("sess-1"));
    assert_eq!(env.workflow_id.as_deref(), Some("wf-1"));
    assert_eq!(env.event_seq, Some(42));
    assert_eq!(*env.verdict(), Verdict::Pass);
    assert_eq!(*env.coverage_state(), CoverageState::Verified);
    assert_eq!(env.warnings, vec!["w1".to_string(), "w2".to_string()]);
    assert_eq!(env.latency_ms, Some(12.5));
    assert_eq!(env.payload, serde_json::json!({"answer": 42}));
    assert!(env.blake3_digest.starts_with("blake3:"));
    assert_eq!(env.evidence_receipt().algorithm, "BLAKE3");
    assert_eq!(env.evidence_receipt().digest, env.blake3_digest);
    assert_eq!(env.evidence_receipt().engine_version, "0.6.0");
    assert_eq!(
        env.evidence_receipt()
            .adapter_versions
            .get("typescript")
            .map(String::as_str),
        Some("1.2.3")
    );
    assert_eq!(
        env.canonical_bytes().expect("canonical bytes"),
        serde_json::to_vec(&serde_json::json!({"answer": 42})).unwrap()
    );
    verify_envelope(&env).expect("fresh envelope verifies");

    // Empty operation id is generated from the canonical payload digest.
    let generated = EnvelopeBuilder::new(String::new(), "0.6.0".to_string())
        .verdict(Verdict::Unknown)
        .coverage_state(CoverageState::Unknown)
        .payload(serde_json::json!({"x": 1}))
        .build()
        .expect("generated id builds");
    assert!(
        generated.operation_id.starts_with("blake3:"),
        "{}",
        generated.operation_id
    );
    assert_eq!(generated.operation_id.len(), "blake3:".len() + 16);
}

#[test]
fn builder_hard_boundary_matrix() {
    // PASS requires VERIFIED coverage — every other state is refused.
    for coverage in [
        CoverageState::Partial,
        CoverageState::Unknown,
        CoverageState::Unavailable,
        CoverageState::Error,
    ] {
        let err = base()
            .verdict(Verdict::Pass)
            .coverage_state(coverage)
            .build()
            .expect_err("pass with non-verified coverage must fail");
        match err {
            EnvelopeError::CoverageVerdictMismatch {
                verdict,
                coverage: c,
            } => {
                assert_eq!(verdict, Verdict::Pass);
                assert_eq!(c, coverage);
            }
            other => panic!("unexpected error: {other}"),
        }
    }

    // FAIL/ERROR with VERIFIED coverage is an allowed verified violation.
    for verdict in [Verdict::Fail, Verdict::Error] {
        let env = base()
            .verdict(verdict)
            .coverage_state(CoverageState::Verified)
            .build()
            .expect("verified violation builds");
        assert_eq!(*env.verdict(), verdict);
    }

    // Non-PASS verdicts build under any coverage.
    for verdict in [
        Verdict::Warn,
        Verdict::Partial,
        Verdict::Unknown,
        Verdict::Unavailable,
    ] {
        assert!(
            base()
                .verdict(verdict)
                .coverage_state(CoverageState::Partial)
                .build()
                .is_ok(),
            "{verdict:?} with partial coverage builds"
        );
    }
}

#[test]
fn verdict_and_coverage_vocabularies() {
    for (verdict, text) in [
        (Verdict::Pass, "PASS"),
        (Verdict::Fail, "FAIL"),
        (Verdict::Warn, "WARN"),
        (Verdict::Partial, "PARTIAL"),
        (Verdict::Unknown, "UNKNOWN"),
        (Verdict::Error, "ERROR"),
        (Verdict::Unavailable, "UNAVAILABLE"),
    ] {
        assert_eq!(verdict.as_str(), text);
        assert_eq!(verdict.is_success(), verdict == Verdict::Pass);
        assert_eq!(verdict.is_non_success(), verdict != Verdict::Pass);
        assert_eq!(
            serde_json::to_string(&verdict).unwrap(),
            format!("\"{text}\""),
            "serde name for {verdict:?}"
        );
    }
    for (coverage, text) in [
        (CoverageState::Verified, "verified"),
        (CoverageState::Partial, "partial"),
        (CoverageState::Unknown, "unknown"),
        (CoverageState::Unavailable, "unavailable"),
        (CoverageState::Error, "error"),
    ] {
        assert_eq!(coverage.allows_pass(), coverage == CoverageState::Verified);
        assert_eq!(
            serde_json::to_string(&coverage).unwrap(),
            format!("\"{text}\""),
            "serde name for {coverage:?}"
        );
    }
}

#[test]
fn helpers_constructors() {
    let ok = helpers::success(
        "op".into(),
        "0.6.0".into(),
        serde_json::json!({"a": 1}),
        Some("r1".into()),
        Some("s1".into()),
    )
    .expect("success builds");
    assert_eq!(*ok.verdict(), Verdict::Pass);
    assert_eq!(ok.repository_id.as_deref(), Some("r1"));
    assert_eq!(ok.snapshot_id.as_deref(), Some("s1"));

    let ok_none = helpers::success(
        "op".into(),
        "0.6.0".into(),
        serde_json::json!({}),
        None,
        None,
    )
    .expect("success with defaults builds");
    assert_eq!(
        ok_none.repository_id.as_deref(),
        Some(""),
        "None defaults to empty string"
    );

    let fail = helpers::failure(
        "op".into(),
        "0.6.0".into(),
        serde_json::json!({}),
        None,
        None,
        "boom".into(),
    )
    .expect("failure builds");
    assert_eq!(*fail.verdict(), Verdict::Fail);
    assert_eq!(*fail.coverage_state(), CoverageState::Verified);
    assert_eq!(fail.warnings, vec!["boom".to_string()]);

    let unavail = helpers::unavailable("op".into(), "0.6.0".into(), "daemon down".into())
        .expect("unavailable builds");
    assert_eq!(*unavail.verdict(), Verdict::Unavailable);
    assert_eq!(*unavail.coverage_state(), CoverageState::Unavailable);
    assert_eq!(unavail.payload, serde_json::json!({}));
    assert_eq!(unavail.warnings, vec!["daemon down".to_string()]);

    let unknown = helpers::unknown(
        "op".into(),
        "0.6.0".into(),
        serde_json::json!({"x": 2}),
        "unsure".into(),
    )
    .expect("unknown builds");
    assert_eq!(*unknown.verdict(), Verdict::Unknown);
    assert_eq!(unknown.payload, serde_json::json!({"x": 2}));

    let partial = helpers::partial(
        "op".into(),
        "0.6.0".into(),
        serde_json::json!({"x": 3}),
        "some gaps".into(),
    )
    .expect("partial builds");
    assert_eq!(*partial.verdict(), Verdict::Partial);
    assert_eq!(*partial.coverage_state(), CoverageState::Partial);
}

#[test]
fn verify_envelope_digest_and_boundary_failures() {
    // Tampered payload: digest mismatch.
    let mut env = base()
        .verdict(Verdict::Pass)
        .coverage_state(CoverageState::Verified)
        .payload(serde_json::json!({"a": 1}))
        .build()
        .expect("builds");
    env.payload = serde_json::json!({"a": 2});
    let err = verify_envelope(&env).expect_err("tampered payload must fail");
    assert!(
        matches!(err, EnvelopeError::Serialization(ref msg) if msg == "Digest mismatch"),
        "{err}"
    );

    // PASS + Partial with a correctly recomputed digest: boundary refusal.
    let mut env = base()
        .verdict(Verdict::Unknown)
        .coverage_state(CoverageState::Unknown)
        .payload(serde_json::json!({"a": 1}))
        .build()
        .expect("builds");
    env.verdict = Verdict::Pass;
    env.coverage_state = CoverageState::Partial;
    let canonical = env.canonical_bytes().unwrap();
    env.blake3_digest = format!("blake3:{}", blake3::hash(&canonical).to_hex());
    let err = verify_envelope(&env).expect_err("pass+partial must fail verification");
    assert!(
        matches!(err, EnvelopeError::CoverageVerdictMismatch { .. }),
        "{err}"
    );
}

#[test]
fn bincode_roundtrip_limits() {
    // Null payload: bincode can encode it (fixed-size variant).
    let null_env = base().build().expect("null payload builds");
    match null_env.to_bytes() {
        Ok(bytes) => {
            let back = autopsy_envelope::EvidenceEnvelope::from_bytes(&bytes)
                .expect("null payload round-trips");
            assert_eq!(back.operation_id, null_env.operation_id);
            assert_eq!(back.payload, serde_json::Value::Null);
        }
        Err(e) => assert!(matches!(e, EnvelopeError::Serialization(_)), "{e}"),
    }

    // Object payloads: bincode v1 cannot encode serde_json::Value maps of
    // unknown size (documented upstream limitation) — must be a clean
    // Serialization error, never a panic or corrupt bytes.
    let obj_env = base()
        .payload(serde_json::json!({"a": 1}))
        .build()
        .expect("builds");
    let err = obj_env
        .to_bytes()
        .expect_err("object payload cannot bincode");
    assert!(matches!(err, EnvelopeError::Serialization(_)), "{err}");

    // Garbage bytes never parse.
    let err = autopsy_envelope::EvidenceEnvelope::from_bytes(&[9, 9, 9, 9])
        .expect_err("garbage must not parse");
    assert!(matches!(err, EnvelopeError::Serialization(_)), "{err}");
}

#[test]
fn json_roundtrip_flattens_payload() {
    let env = base()
        .verdict(Verdict::Pass)
        .coverage_state(CoverageState::Verified)
        .payload(serde_json::json!({"answer": 42, "nested": {"ok": true}}))
        .build()
        .expect("builds");
    let text = serde_json::to_string(&env).expect("serializes");
    let back: autopsy_envelope::EvidenceEnvelope =
        serde_json::from_str(&text).expect("deserializes");
    assert_eq!(back.operation_id, env.operation_id);
    assert_eq!(back.payload, env.payload, "flattened payload reconstructs");
    assert_eq!(
        back.evidence_receipt().digest,
        env.evidence_receipt().digest
    );
    verify_envelope(&back).expect("round-tripped envelope verifies");
}

#[derive(Serialize, Deserialize)]
struct TsProbe {
    #[serde(with = "autopsy_envelope::ts_seconds")]
    at: DateTime<Utc>,
    #[serde(with = "autopsy_envelope::ts_seconds_option")]
    maybe: Option<DateTime<Utc>>,
}

#[test]
fn ts_seconds_modules_roundtrip_and_fallbacks() {
    let probe = TsProbe {
        at: DateTime::from_timestamp(1_700_000_000, 0).unwrap(),
        maybe: Some(DateTime::from_timestamp(1_700_000_123, 0).unwrap()),
    };
    let text = serde_json::to_string(&probe).unwrap();
    let value: serde_json::Value = serde_json::from_str(&text).unwrap();
    assert_eq!(value["at"], serde_json::json!(1_700_000_000));
    assert_eq!(value["maybe"], serde_json::json!(1_700_000_123));
    let back: TsProbe = serde_json::from_str(&text).unwrap();
    assert_eq!(back.at.timestamp(), 1_700_000_000);
    assert_eq!(back.maybe.map(|d| d.timestamp()), Some(1_700_000_123));

    let none_probe = TsProbe {
        at: probe.at,
        maybe: None,
    };
    let text = serde_json::to_string(&none_probe).unwrap();
    let back: TsProbe = serde_json::from_str(&text).unwrap();
    assert!(back.maybe.is_none());

    // Out-of-range timestamps fall back toUtc::now rather than failing.
    let wild: TsProbe =
        serde_json::from_str("{\"at\": 99999999999999999, \"maybe\": 99999999999999999}")
            .expect("out-of-range timestamps fall back");
    assert_eq!(wild.maybe.map(|d| d.timestamp() > 0), Some(true));
}
