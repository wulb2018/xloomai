#![windows_subsystem = "windows"]
mod bridge;
mod desktop;
mod handoff;
mod io;
mod language;
mod pdf;
mod place;
mod resident;
mod service;
mod voice;
use x_bundle as package;

fn select_language() {
    x_ide_text::set(if language::english() {
        x_ide_text::Lang::En
    } else {
        x_ide_text::Lang::Zh
    });
}

fn main() {
    if package::checking_boot() {
        std::process::exit(boot_check());
    }
    select_language();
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

// Only the installed desktop can be probed this way. Do not resume a project,
// start an embedded application or open a user's normal profile.
fn boot_check() -> i32 {
    let Ok(exe) = std::env::current_exe() else {
        return 1;
    };
    if package::embedded(&exe) || exe.with_file_name("release.json").exists() {
        return 1;
    }
    let Ok(home) = tempfile::Builder::new().prefix("x-boot-").tempdir() else {
        return 1;
    };
    std::env::set_var("X_STUDIO_HOME", home.path());
    std::env::set_var("X_STUDIO_HIDDEN", "1");
    std::env::set_var("X_STUDIO_KEY_GROUP", home.path().file_name().unwrap());
    select_language();
    desktop::run();
    if home.close().is_ok() && desktop::boot_ready() {
        i32::from(package::READY)
    } else {
        1
    }
}
