#![cfg_attr(windows, windows_subsystem = "windows")]

#[cfg(any(test, windows))]
mod engine;
#[cfg(windows)]
mod integration;
#[cfg(windows)]
mod lifecycle;
#[cfg(windows)]
mod wizard;

#[cfg(windows)]
fn main() {
    if let Err(message) = lifecycle::start() {
        if std::env::args_os()
            .nth(1)
            .is_some_and(|s| s == "--self-test")
        {
            if std::env::var("GITHUB_ACTIONS").as_deref() == Ok("true") {
                let _ = std::fs::write("artifacts/setup-check/error.txt", &message);
            }
            eprintln!("{message}");
        } else {
            wizard::error(&message);
        }
        std::process::exit(1)
    }
}

#[cfg(not(windows))]
fn main() {
    eprintln!("x2zapret Setup requires Windows x64.");
}
