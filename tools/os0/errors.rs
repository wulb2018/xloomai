//! Pure-memory observations only. No errno lookup, path access or child process.
#![forbid(unsafe_code)]
use std::io::{Cursor, Error, ErrorKind, Read};

fn show(name: &str, error: Error) {
    let raw = error
        .raw_os_error()
        .map_or("null".into(), |code| code.to_string());
    // Debug names are local observations. The catch-all retains the numeric payload.
    let category = match error.kind() {
        ErrorKind::NotFound => "NotFound",
        ErrorKind::AlreadyExists => "AlreadyExists",
        ErrorKind::PermissionDenied => "PermissionDenied",
        ErrorKind::BrokenPipe => "BrokenPipe",
        ErrorKind::UnexpectedEof => "UnexpectedEof",
        ErrorKind::TimedOut => "TimedOut",
        _ => "unmapped",
    };
    println!("{name}\t{category}\t{:?}\t{raw}", error.kind());
}

fn main() -> std::io::Result<()> {
    for kind in [
        ErrorKind::NotFound,
        ErrorKind::AlreadyExists,
        ErrorKind::PermissionDenied,
        ErrorKind::BrokenPipe,
        ErrorKind::TimedOut,
    ] {
        show("constructed", Error::new(kind, "synthetic"));
    }
    // The driver passes only codes actually saved in 141. Reconstructing an
    // io::Error is not a new OS failure, even when it carries a raw code.
    for argument in std::env::args().skip(1) {
        let code: i32 = argument.parse().expect("numeric code");
        show("reconstructed", Error::from_raw_os_error(code));
    }
    let unknown = i32::MAX;
    let e = Error::from_raw_os_error(unknown);
    assert_eq!(e.raw_os_error(), Some(unknown));
    show("synthetic_raw", e);

    let mut input = Cursor::new(b"AB");
    let mut buf = [0; 4];
    let n = input.read(&mut buf)?;
    println!("short_read\t{}\t{n}\t{:?}", buf.len(), &buf[..n]);
    let n = input.read(&mut buf)?;
    println!("eof\t{}\t{n}\t{:?}", buf.len(), &buf[..n]);
    input.set_position(0);
    show("read_exact", input.read_exact(&mut buf).unwrap_err());
    Ok(())
}
