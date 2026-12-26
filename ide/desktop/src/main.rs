#![windows_subsystem = "windows"]
mod bridge;
mod desktop;
mod io;
mod package;
mod resident;
mod service;
mod voice;
fn main() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--resident")) {
        if resident::worker().is_err() {
            std::process::exit(1);
        }
        return;
    }
    desktop::run();
}
