//! autopsy binary entrypoint.

fn main() -> std::process::ExitCode {
    // Ensure sufficient stack space across platforms (Windows MSVC defaults to 1MB, which can overflow in debug builds when parsing large command ASTs).
    // Returning an ExitCode (instead of process::exit) lets the runtime
    // flush coverage instrumentation on exit.
    let builder = std::thread::Builder::new().stack_size(8 * 1024 * 1024);
    let handler = builder
        .spawn(autopsy_cli::run_from_env)
        .expect("failed to spawn main thread");
    let exit_code = handler.join().unwrap_or(3);
    std::process::ExitCode::from(exit_code as u8)
}
