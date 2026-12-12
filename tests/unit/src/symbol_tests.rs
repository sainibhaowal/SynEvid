//! Unit tests for autopsy-symbols crate

#[test]
fn test_symbol_crate_compiles() {
    use autopsy_domain::SymbolId;
    let _id = SymbolId::new("test::function::calculate");
    // This test ensures the symbols crate compiles and is linkable
    // Actual symbol tests are in integration tests
}
