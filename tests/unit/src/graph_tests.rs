//! Unit tests for autopsy-graph crate

#[test]
fn test_graph_crate_compiles() {
    use autopsy_graph::DependencyGraph;
    let _graph = DependencyGraph::new();
    // This test ensures the graph crate compiles and is linkable
    // Actual graph tests are in integration tests
}
