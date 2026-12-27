#![windows_subsystem = "windows"]
mod bridge;
mod desktop;
mod io;
mod pdf;
mod resident;
mod service;
mod voice;
use x_bundle as package;

fn main() {
    let mode = std::env::args_os().nth(1);
    // A stale binding must not open another IDE as a document worker.
    if mode.as_deref() == Some(std::ffi::OsStr::new("--pdf-decode")) {
        std::process::exit(1);
    }
    if mode.as_deref() == Some(std::ffi::OsStr::new("--resident")) {
        if resident::worker().is_err() {
            std::process::exit(1);
        }
        return;
    }
    desktop::run();
}
