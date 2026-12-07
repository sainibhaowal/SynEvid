// Verify test: Unknown behavior (eval, FFI)

pub fn valid_function() -> i32 {
    42
}

// UNKNOWN: FFI call - can't be analyzed
extern "C" {
    fn external_ffi_call(input: i32) -> i32;
}

pub fn call_ffi(input: i32) -> i32 {
    unsafe { external_ffi_call(input) }
}

pub fn static_function() -> i32 {
    42
}