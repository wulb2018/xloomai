#![windows_subsystem = "windows"]
mod bridge;
mod desktop;
mod io;
mod package;
mod pdf;
mod resident;
mod service;
mod voice;
fn main() {
    let mode = std::env::args_os().nth(1);
    if mode.as_deref() == Some(std::ffi::OsStr::new("--pdf-decode")) {
        if pdf::worker().is_err() {
            std::process::exit(1);
        }
        return;
    }
    if mode.as_deref() == Some(std::ffi::OsStr::new("--resident")) {
        if resident::worker().is_err() {
            std::process::exit(1);
        }
        return;
    }
    desktop::run();
}
