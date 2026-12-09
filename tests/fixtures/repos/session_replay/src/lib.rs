// Session test: Replay with divergence

pub fn original_function() -> i32 {
    42
}

pub fn helper(x: i32) -> i32 {
    x * 2
}

pub fn main_function(x: i32) -> i32 {
    original_function() + helper(x)
}

// Divergence point - this function will be modified in replay
pub fn replay_target(x: i32) -> i32 {
    x + 10
}

pub fn use_replay_target(x: i32) -> i32 {
    replay_target(x) * 2
}