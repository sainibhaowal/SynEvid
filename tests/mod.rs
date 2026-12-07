//! Test workspace root
//!
//! This module re-exports all test modules for easy importing.

pub mod support;

#[cfg(test)]
mod tests {
    use super::support::*;

    #[test]
    fn test_workspace_compiles() {
        // Verify the test workspace compiles
    }
}