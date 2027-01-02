//! One approved recording per process. No GUI, model, files, or network.
#[cfg(windows)]
mod windows;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    x_ide_text::set(x_ide_text::system());
    use std::{
        io::{self, Read},
        process::ExitCode,
        sync::mpsc,
        thread,
    };
    use x_capture::{serve, Failure, BEGIN, FINISH};
    if std::env::args_os().nth(1).as_deref() != Some(std::ffi::OsStr::new("--pcm16"))
        || std::env::args_os().len() != 2
    {
        return ExitCode::FAILURE;
    }
    // Wait until the parent has installed its process lifetime guard.
    let mut command = [0u8];
    if io::stdin().read_exact(&mut command).is_err() || command != [BEGIN] {
        return ExitCode::FAILURE;
    }
    let (tx, end) = mpsc::channel();
    thread::spawn(move || {
        if io::stdin().read_exact(&mut command).is_ok() && command == [FINISH] {
            let _ = tx.send(());
        }
    });
    let result = windows::default_input()
        .and_then(|(port, current)| serve(port, current, end, &mut io::stdout().lock()));
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(Failure::Changed) => ExitCode::from(2),
        Err(Failure::Denied) => ExitCode::from(3),
        Err(Failure::Unavailable) => ExitCode::from(4),
        Err(Failure::Interrupted) => ExitCode::from(5),
    }
}

#[cfg(not(windows))]
fn main() -> std::process::ExitCode {
    x_ide_text::set(x_ide_text::system());
    // Other platforms can bind an approved pcm::Port to serve().
    std::process::ExitCode::FAILURE
}
