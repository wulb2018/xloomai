#![windows_subsystem = "windows"]
mod bridge;
mod desktop;
fn main() {
    desktop::run();
}
