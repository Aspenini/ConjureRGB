//! `conjure`, the command line. It talks to the same engine as the window.

#[cfg(windows)]
mod commands;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match commands::run(&arguments) {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("conjure: {message}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    eprintln!("conjure: the engine runs on Windows only so far");
    std::process::ExitCode::FAILURE
}
