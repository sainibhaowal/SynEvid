import importlib.util
import re
from pathlib import Path


SCRIPT = Path(__file__).resolve().parents[1] / "scan-fabricated-output.py"
SPEC = importlib.util.spec_from_file_location("fabricated_output_scanner", SCRIPT)
assert SPEC is not None and SPEC.loader is not None
SCANNER = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(SCANNER)


def test_scanner_targets_executable_sources_not_docs_or_declarations(tmp_path):
    assert SCANNER.should_scan(tmp_path / "src" / "module.rs")
    assert not SCANNER.should_scan(tmp_path / "docs" / "example.md")
    assert not SCANNER.should_scan(tmp_path / "types" / "contract.d.ts")
    assert not SCANNER.should_scan(SCRIPT)


def test_scanner_still_detects_a_hardcoded_operational_count(tmp_path):
    source = tmp_path / "handler.ts"
    source.write_text('return "14 affected callers";', encoding="utf-8")
    patterns = [(re.compile(pattern, re.IGNORECASE), label) for pattern, label in SCANNER.FORBIDDEN_PATTERNS]

    findings = SCANNER.scan_file(source, patterns)

    assert findings
    assert any("affected callers" in label for _, label, _ in findings)


def test_scanner_does_not_treat_domain_words_or_test_descriptions_as_fake_output(tmp_path):
    source = tmp_path / "adapter.rs"
    source.write_text(
        "// placeholder nodes preserve unresolved graph references\n"
        "fn is_placeholder(segment: &str) -> bool { !segment.is_empty() }\n"
        "// TODO: mock the transport in the test suite\n",
        encoding="utf-8",
    )
    patterns = [(re.compile(pattern, re.IGNORECASE), label) for pattern, label in SCANNER.FORBIDDEN_PATTERNS]

    assert SCANNER.scan_file(source, patterns) == []


def test_scanner_detects_a_literal_cache_savings_claim(tmp_path):
    source = tmp_path / "metrics.ts"
    source.write_text("const token_savings = 82;", encoding="utf-8")
    patterns = [(re.compile(pattern, re.IGNORECASE), label) for pattern, label in SCANNER.FORBIDDEN_PATTERNS]

    findings = SCANNER.scan_file(source, patterns)

    assert any("AI/cache" in label for _, label, _ in findings)


def test_scanner_does_not_misclassify_zero_or_inline_rust_fixture_values(tmp_path):
    rust_source = tmp_path / "storage.rs"
    rust_source.write_text(
        "fn no_ai_usage() { let tokens_saved = 0; }\n"
        "#[cfg(test)]\nmod tests {\n"
        "    let event = Event { tokens_saved: 450 };\n"
        "}\n",
        encoding="utf-8",
    )
    patterns = [(re.compile(pattern, re.IGNORECASE), label) for pattern, label in SCANNER.FORBIDDEN_PATTERNS]

    assert SCANNER.scan_file(rust_source, patterns) == []
