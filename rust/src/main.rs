#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]
#[cfg(windows)]
mod desktop;
#[cfg(windows)]
fn main() {
    if let Err(e) = desktop::start() {
        desktop::fatal(&e);
        std::process::exit(1)
    }
}
#[cfg(not(windows))]
fn main() {
    eprintln!("x2zapret требует Windows 10/11 x64.");
    std::process::exit(1)
}
