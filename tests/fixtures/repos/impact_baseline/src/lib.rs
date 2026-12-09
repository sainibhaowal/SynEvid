// Baseline for impact analysis tests

pub fn api_function() -> String {
    "API v1".to_string()
}

pub fn internal_helper() -> i32 {
    42
}

pub fn public_api() -> String {
    format!("Result: {}", internal_helper())
}

mod internal {
    pub fn private_helper() -> i32 {
        24
    }
}

pub fn use_internal() -> i32 {
    internal::private_helper() * 2
}