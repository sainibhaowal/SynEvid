// Session test: Multi-file, multi-commit session

pub fn original_function() -> i32 {
    42
}

pub fn helper(x: i32) -> i32 {
    x * 2
}

pub fn main_function(x: i32) -> i32 {
    original_function() + helper(x)
}

// Added in session
pub fn new_feature(x: i32) -> i32 {
    x + 10
}

pub fn use_new_feature(x: i32) -> i32 {
    new_feature(x) * 2
}

// Modified in session
pub fn modified_function(x: i32) -> i32 {
    x * 3  // Changed from x * 2
}