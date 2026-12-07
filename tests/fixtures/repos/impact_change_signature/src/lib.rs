// Impact test: Changed function signature

pub fn api_function() -> String {
    "API v1".to_string()
}

pub fn internal_helper() -> i32 {
    42
}

// CHANGED: Added new parameter
pub fn public_api(version: &str) -> String {
    format!("Result: {} (v{})", internal_helper(), version)
}

fn internal_helper() -> i32 {
    42
}