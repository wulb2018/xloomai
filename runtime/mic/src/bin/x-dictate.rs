//! One local dictation per process. No device selection, file or network input.
use std::io::{self, Read, Write};
use std::process::ExitCode;

fn main() -> ExitCode {
    const MAX: u64 = 44 + 16_000 * 2 * 300;
    let mut wav = Vec::new();
    if io::stdin().take(MAX + 1).read_to_end(&mut wav).is_err() || wav.len() as u64 > MAX {
        return ExitCode::FAILURE;
    }
    let Ok(text) = x_mic::transcribe(&wav) else {
        return ExitCode::FAILURE;
    };
    if text.len() > 65536
        || text.trim().is_empty()
        || io::stdout().lock().write_all(text.as_bytes()).is_err()
    {
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}
