//! Coverage-gap tests for `inventory.rs` zero-hit lines (measured via
//! llvm-cov 2026-12-13): Mocha as_str (51), Hook kind_str (91),
//! unresolved-specifier suite digest (143–145), exact-extension import
//! resolution (394), empty-base resolution (388), computed/unterminated
//! import literals (461, 464–465), spaced call parens (511–513),
//! computed case names (531).

mod common;

use autopsy_test_impact::{TestCaseKind, TestFramework, discover_inventory};
use common::*;

#[test]
fn framework_as_str_covers_all_variants() {
    assert_eq!(TestFramework::Vitest.as_str(), "vitest");
    assert_eq!(TestFramework::Jest.as_str(), "jest");
    assert_eq!(TestFramework::Mocha.as_str(), "mocha");
}

#[test]
fn hook_and_computed_cases_get_stable_ids() {
    let content = "import { describe, it, beforeEach } from 'vitest';\n\
                   beforeEach('setup', () => {});\n\
                   it(`case-${1}`, () => {});\n";
    let inv = discover_inventory(&files(&[("src/a.test.ts", content)]));
    let suite = &inv.suites["src/a.test.ts"];
    let hook = suite
        .test_cases
        .iter()
        .find(|c| c.kind == TestCaseKind::Hook)
        .expect("beforeEach must scan as Hook");
    assert_eq!(hook.name.as_deref(), Some("setup"));
    assert_eq!(hook.case_id("src/a.test.ts"), "src/a.test.ts::hook::setup");

    let dynamic = suite
        .test_cases
        .iter()
        .find(|c| c.kind == TestCaseKind::Test)
        .expect("computed it() must scan as Test");
    assert_eq!(
        dynamic.name, None,
        "template-literal name is computed, never invented"
    );
    assert_eq!(
        dynamic.case_id("src/a.test.ts"),
        format!("src/a.test.ts::test::@line{}", dynamic.line)
    );
}

#[test]
fn suite_digest_includes_unresolved_specifiers() {
    let broken = discover_inventory(&files(&[("src/broken.spec.js", BROKEN_SPEC_JS)]));
    let broken_suite = &broken.suites["src/broken.spec.js"];
    assert!(
        !broken_suite.unresolved_specifiers.is_empty(),
        "missing-helper import must be unresolved: {:?}",
        broken_suite.unresolved_specifiers
    );

    let resolved = discover_inventory(&files(&[
        ("src/broken.spec.js", BROKEN_SPEC_JS),
        (
            "src/missing-helper.ts",
            "export function helper(): number { return 1; }\n",
        ),
    ]));
    let resolved_suite = &resolved.suites["src/broken.spec.js"];
    assert!(
        resolved_suite.unresolved_specifiers.is_empty(),
        "helper now exists, specifier must resolve: {:?}",
        resolved_suite.unresolved_specifiers
    );

    assert_ne!(
        broken_suite.digest(),
        resolved_suite.digest(),
        "digest must change when unresolved specifiers enter/leave"
    );
    // Deterministic: same inventory -> same digest, 64-char hex.
    let again = discover_inventory(&files(&[("src/broken.spec.js", BROKEN_SPEC_JS)]));
    assert_eq!(
        broken_suite.digest(),
        again.suites["src/broken.spec.js"].digest()
    );
    assert_eq!(broken_suite.digest().len(), 64);
}

#[test]
fn exact_extension_import_resolves_without_probing() {
    let inv = discover_inventory(&files(&[
        ("src/util.ts", UTIL_TS),
        (
            "src/a.test.ts",
            "import { describe, it, expect } from 'vitest';\nimport { add } from './util.ts';\ndescribe('a', () => { it('works', () => { expect(add(1, 2)).toBe(3); }); });\n",
        ),
    ]));
    let suite = &inv.suites["src/a.test.ts"];
    assert!(
        suite.mapped_sources.iter().any(|s| s == "src/util.ts"),
        "exact './util.ts' specifier must resolve: mapped={:?} unresolved={:?}",
        suite.mapped_sources,
        suite.unresolved_specifiers
    );
}

#[test]
fn spaced_call_parens_still_scan_case_names() {
    let content = "import { describe, it } from 'vitest';\ndescribe ('spaced suite', () => {\n  it ('works', () => {});\n});\n";
    let inv = discover_inventory(&files(&[("src/a.test.ts", content)]));
    let suite = &inv.suites["src/a.test.ts"];
    let names: Vec<Option<String>> = suite.test_cases.iter().map(|c| c.name.clone()).collect();
    assert_eq!(
        names,
        vec![Some("spaced suite".to_string()), Some("works".to_string())],
        "space before '(' must not hide declaration names: {names:?}"
    );
}

#[test]
fn unterminated_and_computed_import_literals_are_not_recorded() {
    let content = "import { describe, it } from 'vitest';\n\
                   import x from './unterminated\n\
                   import y from `./mod-${name}`;\n\
                   describe('a', () => { it('works', () => {}); });\n";
    let inv = discover_inventory(&files(&[("src/a.test.ts", content)]));
    let suite = &inv.suites["src/a.test.ts"];
    assert!(
        suite.mapped_sources.is_empty(),
        "computed/unterminated specifiers must not map: {:?}",
        suite.mapped_sources
    );
    assert!(
        suite.unresolved_specifiers.is_empty(),
        "computed/unterminated specifiers must not be recorded at all: {:?}",
        suite.unresolved_specifiers
    );
    assert_eq!(suite.frameworks, vec![TestFramework::Vitest]);
}

#[test]
fn root_dot_import_is_unresolvable() {
    let content = "import { describe, it } from 'vitest';\nimport x from '.';\ndescribe('a', () => { it('works', () => { expect(x).toBeUndefined(); }); });\n";
    let inv = discover_inventory(&files(&[("a.test.ts", content)]));
    let suite = &inv.suites["a.test.ts"];
    assert!(
        suite.unresolved_specifiers.iter().any(|s| s == "."),
        "import '.' from a root file normalizes to empty base and must be unresolved: {:?}",
        suite.unresolved_specifiers
    );
}
