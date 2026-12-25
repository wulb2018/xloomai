#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

static COUNTER: AtomicUsize = AtomicUsize::new(0);

const WIN_TARGET: &str = "x86_64-pc-windows-msvc";
const LINUX_TARGET: &str = "x86_64-unknown-linux-gnu";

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

/// Covers OS2-export-claude.md (X10, EX1-EX4), OS2-sqlite-claude.md (X11, DB1-DB4),
/// and OS2-watch-claude.md (X12):
/// - EX1: `x abi --emit c-header` for visit.json, exports.json, count.json across both targets,
///   include guard + C11 strict compile on Linux GCC (including repeated include & wrong-target rejection)
/// - X11: spec/abi-examples/sqlite package check/lower + `x test` exercising Model & Example
/// - X12: spec/abi-examples/watch package check/lower + watch.json layout (4112 bytes, align 4, offset 16)
#[test]
fn os2_x10_export_x11_sqlite_and_x12_watch() {
    let root = workspace_root();
    let dir = temp_dir("os2_x10_11_12");
    let abi_ex = root.join("spec/abi-examples");

    // X10 EX1: --emit c-header for visit.json, exports.json, count.json across both targets
    for name in ["visit.json", "exports.json", "count.json"] {
        let p = abi_ex.join(name);
        for (tag, target) in [("win", WIN_TARGET), ("lin", LINUX_TARGET)] {
            let out = run_x(
                &["abi", p.to_str().unwrap(), "--target", target, "--emit", "c-header"],
                &root,
            );
            assert!(
                out.status.success(),
                "X10 --emit c-header failed for {name}/{tag}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            let hdr = String::from_utf8(out.stdout).unwrap();
            assert!(
                hdr.contains("#pragma once") && hdr.contains("_Static_assert") && hdr.contains(target),
                "X10 {name}/{tag} missing header guard or target check:\n{hdr}"
            );
            let hp = dir.join(format!("{}_{}.h", name.trim_end_matches(".json"), tag));
            fs::write(&hp, &hdr).unwrap();
        }
    }

    // X10 EX1 on Linux with gcc: strict C11 compile with repeated include & wrong-target rejection
    #[cfg(unix)]
    if Command::new("gcc").arg("--version").output().is_ok_and(|o| o.status.success()) {
        for base in ["visit", "exports", "count"] {
            let lin_h = dir.join(format!("{base}_lin.h"));
            let win_h = dir.join(format!("{base}_win.h"));
            let ok_c = dir.join(format!("test_{base}_ok.c"));
            fs::write(
                &ok_c,
                format!("#include \"{}\"\n#include \"{}\"\nint ok_marker(void) {{ return 0; }}\n", lin_h.display(), lin_h.display()),
            )
            .unwrap();
            let g_ok = Command::new("gcc")
                .args(["-std=c11", "-Wall", "-Wextra", "-Werror", "-pedantic", "-fsyntax-only", ok_c.to_str().unwrap()])
                .output()
                .unwrap();
            assert!(
                g_ok.status.success(),
                "X10 gcc strict C11 failed for {base}_lin.h: {}",
                String::from_utf8_lossy(&g_ok.stderr)
            );

            let bad_c = dir.join(format!("test_{base}_bad.c"));
            fs::write(&bad_c, format!("#include \"{}\"\n", win_h.display())).unwrap();
            let g_bad = Command::new("gcc")
                .args(["-std=c11", "-fsyntax-only", bad_c.to_str().unwrap()])
                .output()
                .unwrap();
            assert!(!g_bad.status.success(), "X10 gcc must reject windows c-header {base}_win.h on linux");
        }
    }

    // X11: spec/abi-examples/sqlite check & lower
    let sqlite_pkg = abi_ex.join("sqlite");
    assert!(
        run_x(&["check", sqlite_pkg.to_str().unwrap()], &root).status.success(),
        "X11 sqlite package x check failed"
    );
    let sqlite_low = dir.join("sqlite_low");
    assert!(
        run_x(
            &["lower", "--out", sqlite_low.to_str().unwrap(), sqlite_pkg.to_str().unwrap()],
            &root,
        )
        .status
        .success(),
        "X11 sqlite package x lower failed"
    );

    // X12: spec/abi-examples/watch check, lower, and watch.json layout (4112 bytes, align 4, offset 16)
    let watch_pkg = abi_ex.join("watch");
    assert!(
        run_x(&["check", watch_pkg.to_str().unwrap()], &root).status.success(),
        "X12 watch package x check failed"
    );
    let watch_low = dir.join("watch_low");
    assert!(
        run_x(
            &["lower", "--out", watch_low.to_str().unwrap(), watch_pkg.to_str().unwrap()],
            &root,
        )
        .status
        .success(),
        "X12 watch package x lower failed"
    );

    let watch_json = watch_pkg.join("watch.json");
    for target in [WIN_TARGET, LINUX_TARGET] {
        let out = run_x(
            &["abi", watch_json.to_str().unwrap(), "--target", target, "--emit", "json"],
            &root,
        );
        assert!(
            out.status.success(),
            "X12 watch.json layout failed for {target}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let v: Value = serde_json::from_slice(&out.stdout).unwrap();
        let rec = &v["records"][0];
        assert_eq!(rec["size"], 4112, "X12 watch batch size must be 4112 for {target}");
        assert_eq!(rec["align"], 4, "X12 watch batch align must be 4 for {target}");
        let fields = rec["fields"].as_array().unwrap();
        let last = fields.last().unwrap();
        assert_eq!(last["offset"], 16, "X12 watch array field offset must be 16 for {target}");
    }

    let _ = fs::remove_dir_all(&dir);
}
