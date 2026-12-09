// Session test: Simple edit session

pub fn original_function() -> i32 {
    42
}

pub fn helper(x: i32) -> i32 {
    x * 2
}

pub fn main_function(x: i32) -> i32 {
    original_function() + helper(x)
}