#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Barrier};
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

static COUNTER: AtomicUsize = AtomicUsize::new(0);

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn bin_path(name: &str) -> PathBuf {
    let exe = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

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

fn run_x(args: &[&str], cwd: &Path) -> std::process::Output {
    Command::new(bin_path("x"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to execute x")
}

/// Covers OS7-R29-codex.md (225):
/// - `xhost --allow-read` splits on the FIRST `=` losslessly, supporting paths containing
///   Chinese characters, spaces, and multiple `=` signs.
/// - Malformed `--allow-read` without `=` exits with usage error code 2.
#[test]
fn os7_r29_225_xhost_allow_path_with_equals_unicode_and_spaces() {
    let root = workspace_root();
    let dir = temp_dir("os7_r29_225");
    let src = dir.join("reader.x");
    fs::write(
        &src,
        r#"use std.fs

/// 读取目录文本。
strand Reader @1 {
    need dir: fs.Folder@1

    /// 读取 note.txt。
    tool read_note() -> Result[String, fs.FsErr] {
        return dir.read_text("note.txt")
    }
}
"#,
    )
    .unwrap();

    let out_dir = dir.join("out");
    let b = run_x(
        &["build", "--out", out_dir.to_str().unwrap(), src.to_str().unwrap()],
        &root,
    );
    assert!(
        b.status.success(),
        "x build reader.x failed:\n{}",
        String::from_utf8_lossy(&b.stderr)
    );
    let xs = out_dir.join("reader.Reader.xs");
    assert!(xs.exists());

    // Directory containing Chinese, spaces, and multiple '=' characters
    let special_dir = dir.join("中文 dir a=1=2");
    fs::create_dir_all(&special_dir).unwrap();
    fs::write(special_dir.join("note.txt"), "hello-equals-ok").unwrap();

    let allow_arg = format!("reader.Reader.dir={}", special_dir.display());
    let run = Command::new(bin_path("xhost"))
        .args([
            "--allow-read",
            &allow_arg,
            xs.to_str().unwrap(),
            "--call-json",
            "1.read_note={}",
        ])
        .current_dir(&dir)
        .output()
        .expect("run xhost");
    let stdout = String::from_utf8_lossy(&run.stdout);
    let stderr = String::from_utf8_lossy(&run.stderr);
    assert!(
        run.status.success() && stdout.contains("hello-equals-ok"),
        "xhost with '=' in path failed:\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}"
    );

    // Malformed --allow-read without '=' must exit 2
    let bad = Command::new(bin_path("xhost"))
        .args(["--allow-read", "reader.Reader.dir", xs.to_str().unwrap()])
        .current_dir(&dir)
        .output()
        .expect("run xhost malformed");
    assert_eq!(bad.status.code(), Some(2), "malformed --allow-read must exit 2");

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS7-R29-codex.md (222):
/// - Four concurrent independent `xhost` processes race `Folder.rename("src.txt", "dst.txt")`:
///   - When `dst.txt` does not exist, EXACTLY ONE succeeds, `dst.txt` has exact original bytes, `src.txt` is gone.
///   - When `dst.txt` already exists, ZERO succeed and both files remain intact.
#[test]
fn os7_r29_222_folder_concurrent_no_overwrite_rename() {
    let root = workspace_root();
    let dir = temp_dir("os7_r29_222");
    let src = dir.join("mover.x");
    fs::write(
        &src,
        r#"use std.fs

/// 并发无覆盖改名。
strand Mover @1 {
    need dir: fs.Folder@1

    /// 把 src.txt 改名为 dst.txt。
    tool move_once() -> Result[Unit, fs.FsErr] uses fire {
        const res = fire dir.rename(path: "src.txt", to: "dst.txt")
            compensate none
        return res
    }
}
"#,
    )
    .unwrap();

    let out_dir = dir.join("out");
    let b = run_x(
        &["build", "--out", out_dir.to_str().unwrap(), src.to_str().unwrap()],
        &root,
    );
    assert!(
        b.status.success(),
        "x build mover.x failed:\n{}",
        String::from_utf8_lossy(&b.stderr)
    );
    let xs = out_dir.join("mover.Mover.xs");
    assert!(xs.exists());

    let work = dir.join("work");
    fs::create_dir_all(&work).unwrap();
    let allow_arg = format!("mover.Mover.dir={}", work.display());
    let xhost_exe = bin_path("xhost");

    let run_4_race = |work_dir: &Path| -> usize {
        let barrier = Arc::new(Barrier::new(4));
        let mut handles = Vec::new();
        for _ in 0..4 {
            let b = Arc::clone(&barrier);
            let exe = xhost_exe.clone();
            let allow = allow_arg.clone();
            let xs_s = xs.to_str().unwrap().to_string();
            let cwd = work_dir.to_path_buf();
            handles.push(thread::spawn(move || {
                b.wait();
                let out = Command::new(&exe)
                    .args([
                        "--allow-write",
                        &allow,
                        &xs_s,
                        "--call-json",
                        "1.move_once={}",
                    ])
                    .current_dir(&cwd)
                    .output()
                    .expect("run xhost mover");
                let s = String::from_utf8_lossy(&out.stdout).to_string();
                out.status.success() && s.contains("\"ok\"")
            }));
        }
        handles
            .into_iter()
            .map(|h| h.join().unwrap())
            .filter(|&ok| ok)
            .count()
    };

    // Case 1: dst.txt does not exist -> exactly 1 winner
    fs::write(work.join("src.txt"), b"payload-unique").unwrap();
    let wins = run_4_race(&work);
    assert_eq!(wins, 1, "expected exactly 1 rename winner, got {wins}");
    assert!(!work.join("src.txt").exists(), "src.txt should be moved");
    assert_eq!(fs::read(work.join("dst.txt")).unwrap(), b"payload-unique");

    // Case 2: dst.txt already exists -> 0 winners, both intact
    fs::write(work.join("src.txt"), b"new-source").unwrap();
    let wins_exists = run_4_race(&work);
    assert_eq!(
        wins_exists, 0,
        "expected 0 winners when dst.txt exists, got {wins_exists}"
    );
    assert_eq!(fs::read(work.join("src.txt")).unwrap(), b"new-source");
    assert_eq!(fs::read(work.join("dst.txt")).unwrap(), b"payload-unique");

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS7-recovery-claude.md (AC7-AC10 `policy.x`), OS7-X29-tray-claude.md,
/// and OS7-X29-save-claude.md:
/// - `ide/recovery/policy.x`, `archive.x`, `permissions.x` pass `fmt --check` and `--offline --locked` build
/// - `ide/x/{agent.x,library.x,model.x}` pass `fmt --check` and `--offline` build
/// - `ide/desktop/src/desktop/tray.rs` deliverable exists
#[test]
fn os7_x29_policy_tray_and_recovery_build() {
    let root = workspace_root();
    let dir = temp_dir("os7_policy_tray");

    assert!(
        root.join("ide/desktop/src/desktop/tray.rs").exists(),
        "missing ide/desktop/src/desktop/tray.rs"
    );

    let rec_dir = root.join("ide/recovery");
    for f in ["policy.x", "archive.x", "permissions.x"] {
        assert!(rec_dir.join(f).exists(), "missing ide/recovery/{f}");
    }
    assert!(
        run_x(&["check", rec_dir.to_str().unwrap()], &root)
            .status
            .success(),
        "x check ide/recovery failed"
    );
    let rec_out = dir.join("rec_out");
    let b_rec = run_x(
        &[
            "build",
            rec_dir.to_str().unwrap(),
            "--offline",
            "--locked",
            "--out",
            rec_out.to_str().unwrap(),
        ],
        &root,
    );
    assert!(
        b_rec.status.success(),
        "x build ide/recovery --offline --locked failed:\n{}",
        String::from_utf8_lossy(&b_rec.stderr)
    );
    assert!(rec_out.join("recovery.Permissions.xs").exists());
    assert!(rec_out.join("recovery.Archive.xs").exists());

    let ide_x = root.join("ide/x");
    for f in ["agent.x", "library.x", "model.x"] {
        let p = ide_x.join(f);
        assert!(
            run_x(&["fmt", "--check", p.to_str().unwrap()], &root)
                .status
                .success(),
            "ide/x/{f} fmt --check failed"
        );
    }
    let ide_out = dir.join("ide_out");
    let b_ide = run_x(
        &[
            "build",
            ide_x.to_str().unwrap(),
            "--offline",
            "--out",
            ide_out.to_str().unwrap(),
        ],
        &root,
    );
    assert!(
        b_ide.status.success(),
        "x build ide/x --offline failed:\n{}",
        String::from_utf8_lossy(&b_ide.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}
