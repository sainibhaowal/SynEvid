// Verify test: Known invariant violations

pub fn valid_function() -> i32 {
    42
}

// VIOLATION: Unused symbol
fn unused_function() -> i32 {
    99
}

pub fn valid_function2() -> String {
    "valid".to_string()
}

// VIOLATION: Dead code
fn dead_code() -> i32 {
    let x = 1;
    let y = 2;
    x + y // y is never used
}

pub fn another_valid() -> bool {
    true
}