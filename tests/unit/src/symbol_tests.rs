//! Unit tests for autopsy-symbols crate

#[test]
fn test_symbol_crate_compiles() {
    // Just verify the crate compiles and is accessible
    use autopsy_domain::SymbolId;
    let _id = SymbolId::new("test::function::calculate");
    assert!(true);
}