#![windows_subsystem = "windows"]
mod bridge;
mod desktop;
mod io;
mod package;
mod service;
mod voice;
fn main() {
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new(voice::local::MODE)) {
        if voice::local::worker().is_err() {
            std::process::exit(1);
        }
        return;
    }
    desktop::run();
}
