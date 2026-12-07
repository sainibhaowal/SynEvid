//! Test support utilities
//!
//! Common utilities for all test layers: daemon management, temp repos, evidence verification.

pub mod daemon;
pub mod temp_repo;
pub mod evidence;
pub mod fixtures;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn support_module_compiles() {
        // Verify support module compiles
    }
}