// Verify test: All invariants pass

pub fn valid_function() -> i32 {
    42
}

pub fn another_valid() -> String {
    "valid".to_string()
}

pub fn helper(x: i32) -> i32 {
    x * 2
}

pub fn use_helper(x: i32) -> i32 {
    helper(x) + 1
}