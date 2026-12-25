#![windows_subsystem = "windows"]
mod bridge;
mod desktop;
mod io;
mod service;
mod voice;
fn main() {
    desktop::run();
}
