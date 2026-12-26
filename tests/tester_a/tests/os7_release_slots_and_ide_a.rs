#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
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

fn python_bin() -> &'static str {
    if cfg!(windows) {
        "python"
    } else {
        "python3"
    }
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

/// Covers OS7-release-claude.md (X27), OS7-slots-claude.md (X28), and OS7-L28-linux.md (L28):
/// - `spec/examples/installer.x` passes fmt --check, check, lower, build
/// - `tools/release/recover.py --smoke` verifies 9-stage dual-slot recovery & 10 decision cases
#[test]
fn os7_release_slots_installer_and_l28_smoke() {
    let root = workspace_root();
    let dir = temp_dir("os7_release");

    let inst = root.join("spec/examples/installer.x");
    let inst_s = inst.to_str().unwrap();
    assert!(run_x(&["fmt", "--check", inst_s], &root).status.success(), "installer.x fmt");
    assert!(run_x(&["check", inst_s], &root).status.success(), "installer.x check");
    assert!(run_x(&["lower", inst_s], &root).status.success(), "installer.x lower");
    let out_dir = dir.join("out_inst");
    let b = run_x(&["build", "--out", out_dir.to_str().unwrap(), inst_s], &root);
    assert!(
        b.status.success(),
        "installer.x build failed:\n{}\n{}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );

    // L28 smoke verification (Windows + Linux WSL)
    let out = Command::new(python_bin())
        .args(["-B", "tools/release/recover.py", "--smoke"])
        .current_dir(&root)
        .output()
        .expect("failed to run tools/release/recover.py --smoke");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "recover.py --smoke failed:\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}"
    );
    let doc: serde_json::Value =
        serde_json::from_str(stdout.trim()).expect("parse recover.py JSON");
    assert!(doc.is_object(), "expected JSON object from recover.py: {doc}");

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS7-ide-{pages,paths,restore,settings,timers}-claude.md (X29):
/// - `ide/x/` passes `x check` and `x fmt --check` on all X29 modules
/// - `ide/x/targets.x`, `schedule.x`, `agent.x`, `model.x`, `library.x`, `player.x` build cleanly
#[test]
fn os7_ide_x29_modules_check_fmt_and_build() {
    let root = workspace_root();
    let dir = temp_dir("os7_ide_x29");
    let ide_x = root.join("ide/x");

    for file in [
        "targets.x",
        "schedule.x",
        "agent.x",
        "model.x",
        "library.x",
        "player.x",
        "computer.x",
    ] {
        let p = ide_x.join(file);
        assert!(p.exists(), "missing ide/x/{file}");
        let f = run_x(&["fmt", "--check", p.to_str().unwrap()], &root);
        assert!(
            f.status.success(),
            "ide/x/{file} fmt --check failed:\n{}",
            String::from_utf8_lossy(&f.stderr)
        );
    }

    let chk = run_x(&["check", ide_x.to_str().unwrap()], &root);
    assert!(
        chk.status.success(),
        "x check ide/x failed:\n{}\n{}",
        String::from_utf8_lossy(&chk.stdout),
        String::from_utf8_lossy(&chk.stderr)
    );

    let out_dir = dir.join("ide_out");
    let b = run_x(
        &[
            "build",
            ide_x.to_str().unwrap(),
            "--offline",
            "--out",
            out_dir.to_str().unwrap(),
        ],
        &root,
    );
    assert!(
        b.status.success(),
        "x build ide/x failed:\n{}\n{}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}
