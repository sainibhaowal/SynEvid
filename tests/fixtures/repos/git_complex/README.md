# Fixture: git_complex

Repository fixture for Phase 9 suites (spec §4.1). Expectations: MANIFEST.json in this directory.

Static snapshot of the generated history (100 commits, 5 branches, 1 merge). Regenerate full .git history with:

    cargo run -p tests_fixtures_gen --bin generate-fixtures -- <dest>
