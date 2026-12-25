#![cfg(target_arch = "x86_64")]

use std::fs;
use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use x_files::{Folder, RawCode, Reason, Source, MAX_PART};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn temp_dir(prefix: &str) -> PathBuf {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "xloom_{prefix}_{}_{}_{}",
        std::process::id(),
        nanos,
        n
    ));
    fs::create_dir_all(&dir).unwrap();
    dir
}

/// Covers OS1-open-reader-codex.md OR1-OR7:
/// - OR1: relative path validation, hidden, directory, protected own dir/file, protected root
/// - OR2: symlink/junction rejection & missing file System + RawCode::Value
/// - OR3: binary bytes, two independent readers, interleaved read and read_at
/// - OR4: empty file, 0-cap read, exact-fill, short read + EOF, set_position past EOF
/// - OR5: MAX_PART (4 MiB) boundary, i64::MAX position & overflow
/// - OR6: rename/recreate/append object identity
/// - OR7: close, Drop, repeated open/close
#[test]
fn os1_open_reader_or1_to_or7() {
    let dir = temp_dir("os1_open_reader");
    let sub = dir.join("sub");
    let protected_dir = dir.join("protected");
    fs::create_dir_all(&sub).unwrap();
    fs::create_dir_all(&protected_dir).unwrap();

    let bin_data: Vec<u8> = vec![0x00, 0x01, 0x41, 0xFF, 0x80, 0x7F, 0xFE, 0x0A, 0x0D, 0x42];
    fs::write(dir.join("bin.dat"), &bin_data).unwrap();
    fs::write(dir.join("empty.dat"), b"").unwrap();
    fs::write(dir.join(".hidden"), b"secret").unwrap();
    fs::write(protected_dir.join("secret.txt"), b"locked").unwrap();
    fs::write(sub.join("nested.txt"), b"nested").unwrap();

    let folder = Folder::open(&dir, false).expect("read-only folder");
    let own = vec![fs::canonicalize(&protected_dir).unwrap()];

    // OR1: reject empty, .., absolute, hidden, directory, protected dir/file, protected root
    for (bad, expected_src) in [
        ("", Source::Library),
        ("../escape", Source::Library),
        (".hidden", Source::Policy),
        ("protected/secret.txt", Source::Policy),
    ] {
        let err = folder
            .open_reader(bad, &own)
            .err()
            .unwrap_or_else(|| panic!("OR1 should reject {bad}"));
        let failure = err.failure.expect("failure cause");
        assert_eq!(
            failure.source, expected_src,
            "OR1 {bad} unexpected source: {failure:?}"
        );
        assert_eq!(failure.raw, RawCode::Absent);
        let dbg = format!("{err:?}");
        assert!(
            !dbg.contains("secret") && !dbg.contains(".hidden"),
            "OR1 leaked in Debug: {dbg}"
        );
    }
    let dir_err = folder
        .open_reader("sub", &own)
        .err()
        .expect("OR1 should reject directory");
    assert_eq!(dir_err.failure.unwrap().reason, Reason::WrongKind);
    let abs = dir.join("bin.dat").to_string_lossy().to_string();
    assert!(folder.open_reader(&abs, &own).is_err(), "OR1 must reject absolute path");

    // Protected root itself
    let root_own = vec![fs::canonicalize(&dir).unwrap()];
    let root_err = folder
        .open_reader("bin.dat", &root_own)
        .err()
        .expect("OR1 protected root must fail");
    assert_eq!(root_err.failure.unwrap().reason, Reason::Protected);

    // OR2: missing file -> System + RawCode::Value
    let miss = folder
        .open_reader("no_such_file.dat", &own)
        .err()
        .expect("OR2 missing must fail");
    let mfail = miss.failure.unwrap();
    assert_eq!(mfail.source, Source::System);
    assert_eq!(mfail.reason, Reason::Missing);
    assert!(matches!(mfail.raw, RawCode::Value { .. }), "OR2 missing raw: {:?}", mfail.raw);

    // OR2: leaf symlink rejected (if OS allows symlink creation in this test env)
    #[cfg(unix)]
    {
        use std::os::unix::fs::symlink;
        symlink(dir.join("bin.dat"), dir.join("link.dat")).unwrap();
        assert!(folder.open_reader("link.dat", &own).is_err(), "OR2 leaf symlink must be rejected");
        symlink(&sub, dir.join("link_dir")).unwrap();
        assert!(
            folder.open_reader("link_dir/nested.txt", &own).is_err(),
            "OR2 dir symlink must be rejected"
        );
    }

    // OR3: two independent readers, binary bytes, interleaved read & read_at
    let mut r1 = folder.open_reader("bin.dat", &own).expect("open r1");
    let mut r2 = folder.open_reader("bin.dat", &own).expect("open r2");
    assert_eq!(r1.position(), 0);
    assert_eq!(r2.position(), 0);

    let c1 = r1.read(4).unwrap();
    assert_eq!(c1.bytes, &bin_data[0..4]);
    assert_eq!(r1.position(), 4);
    assert_eq!(r2.position(), 0);
    assert!(!c1.detail.eof_observed, "OR4 full read must not assert eof_observed");

    // read_at must NOT move sequential position (including Windows seek_read!)
    let at_mid = r1.read_at(2, 3).unwrap();
    assert_eq!(at_mid.bytes, &bin_data[2..5]);
    assert_eq!(r1.position(), 4, "OR3 read_at must not alter position");

    let at_eof = r1.read_at(8, 10).unwrap();
    assert_eq!(at_eof.bytes, &bin_data[8..10]);
    assert!(at_eof.detail.eof_observed, "OR4 short read at EOF must set eof_observed");
    assert_eq!(r1.position(), 4, "OR3 short read_at must not alter position");

    // Next sequential read on r1 continues from 4
    let c2 = r1.read(3).unwrap();
    assert_eq!(c2.bytes, &bin_data[4..7]);
    assert_eq!(r1.position(), 7);

    // r2 is completely independent
    let r2_all = r2.read(20).unwrap();
    assert_eq!(r2_all.bytes, bin_data);
    assert!(r2_all.detail.eof_observed);
    assert_eq!(r2.position(), 10);

    // OR4: empty file, 0-capacity read, set_position past EOF does not extend file
    let mut re = folder.open_reader("empty.dat", &own).unwrap();
    let zero_cap = re.read(0).unwrap();
    assert!(zero_cap.bytes.is_empty());
    assert!(!zero_cap.detail.eof_observed, "OR4 zero-capacity read has no EOF evidence");
    let empty_eof = re.read(5).unwrap();
    assert!(empty_eof.bytes.is_empty());
    assert!(empty_eof.detail.eof_observed);
    assert_eq!(empty_eof.detail.requested, Some(5));
    assert_eq!(empty_eof.detail.completed, Some(0));

    re.set_position(1000).unwrap();
    assert_eq!(re.position(), 1000);
    assert_eq!(fs::metadata(dir.join("empty.dat")).unwrap().len(), 0);
    let past = re.read(4).unwrap();
    assert!(past.bytes.is_empty());
    assert!(past.detail.eof_observed);
    assert_eq!(re.position(), 1000);
    re.close();

    // OR5: 4 MiB boundary, i64::MAX position & overflow
    let too_big = r1.read(MAX_PART + 1).err().expect("OR5 MAX_PART+1 must fail");
    assert_eq!(too_big.failure.unwrap().reason, Reason::TooLarge);
    assert_eq!(too_big.completed, Some(0));
    assert_eq!(r1.position(), 7, "OR5 failed read must not change position");

    let at_max_ok = r1.read_at(i64::MAX as u64, 0).expect("OR5 i64::MAX + 0 is valid");
    assert!(at_max_ok.bytes.is_empty());
    let overflow = r1
        .read_at(i64::MAX as u64, 1)
        .err()
        .expect("OR5 i64::MAX + 1 must fail");
    assert_eq!(overflow.failure.unwrap().reason, Reason::InvalidPosition);
    assert_eq!(overflow.completed, Some(0));
    assert_eq!(r1.position(), 7);

    let bad_pos = r1
        .set_position((i64::MAX as u64) + 1)
        .err()
        .expect("OR5 > i64::MAX set_position must fail");
    assert_eq!(bad_pos.failure.unwrap().reason, Reason::InvalidPosition);
    assert_eq!(r1.position(), 7);

    // Exact MAX_PART read on small file succeeds with EOF
    let max_ok = r1.read_at(0, MAX_PART).expect("OR5 exact MAX_PART is allowed");
    assert_eq!(max_ok.bytes, bin_data);
    assert!(max_ok.detail.eof_observed);

    // OR7: explicit close & drop
    r1.close();
    drop(r2);

    // OR6: rename + recreate + append to original object
    let orig_path = dir.join("obj.txt");
    let moved_path = dir.join("obj_moved.txt");
    fs::write(&orig_path, b"OLD1").unwrap();
    let mut r_old = folder.open_reader("obj.txt", &own).unwrap();
    assert_eq!(r_old.read(4).unwrap().bytes, b"OLD1");

    if fs::rename(&orig_path, &moved_path).is_ok() {
        fs::write(&orig_path, b"NEW_FILE").unwrap();
        let mut f_append = fs::OpenOptions::new().append(true).open(&moved_path).unwrap();
        f_append.write_all(b"+APP").unwrap();
        drop(f_append);

        // Old reader follows opened object and sees appended bytes
        assert_eq!(r_old.read(10).unwrap().bytes, b"+APP");
        // New reader opens new file at original path
        let mut r_new = folder.open_reader("obj.txt", &own).unwrap();
        assert_eq!(r_new.read(16).unwrap().bytes, b"NEW_FILE");
        r_new.close();
    }
    r_old.close();

    // OR7: repeated open/close works cleanly
    for _ in 0..8 {
        let mut r = folder.open_reader("bin.dat", &own).unwrap();
        assert_eq!(r.read(2).unwrap().bytes, &bin_data[0..2]);
        r.close();
    }

    let _ = fs::remove_dir_all(&dir);
}
