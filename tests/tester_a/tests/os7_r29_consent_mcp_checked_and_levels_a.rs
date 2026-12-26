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

/// Covers OS6-L24-L26-host-linux.md (L25 explicit audio source local volume):
/// Runs `tools/os6/levels.py` (lists Windows input names on Windows; reports Unsupported cleanly on headless Linux).
#[test]
fn os6_l25_levels_probe() {
    let root = workspace_root();
    let out = Command::new(python_bin())
        .args(["-B", "tools/os6/levels.py"])
        .current_dir(&root)
        .output()
        .expect("failed to run tools/os6/levels.py");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    #[cfg(windows)]
    {
        assert!(
            out.status.success(),
            "tools/os6/levels.py failed on Windows:\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}"
        );
        assert!(
            !stdout.trim().is_empty(),
            "expected non-empty output from tools/os6/levels.py"
        );
    }
    #[cfg(not(windows))]
    {
        // Without a platform capture backend on Linux, levels.py builds cleanly and reports Unsupported.
        assert!(
            out.status.success() || stderr.contains("Unsupported"),
            "unexpected tools/os6/levels.py failure on Linux:\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}"
        );
    }
}

/// Covers OS7-X29-profile-claude.md (offline locked recovery/controller builds & stamp),
/// OS7-R29-codex.md (consent, preview, supervise), and OS7-L29-mcp-linux.md (CHECKED.md):
/// - Verifies `ide/recovery/x.lock` and `ide/controller/x.lock` build offline & locked
/// - Verifies `controller.Configuration.tools.json` exposes `stamp`
/// - Verifies `recovery.Permissions.xs`, `recovery.Archive.xs`, `recovery.Inbox.xs`
/// - Verifies `xide.Studio.xs` & `xide.TimerView.xs` build cleanly and `x_agent --example supervise` builds offline
#[test]
fn os7_r29_x29_locked_packages_stamp_and_supervise() {
    let root = workspace_root();
    let dir = temp_dir("os7_r29_locked");

    for rel in [
        "runtime/core/consent.md",
        "runtime/mcp/CHECKED.md",
        "runtime/agent/examples/supervise.rs",
        "ide/recovery/x.lock",
        "ide/controller/x.lock",
        "tools/release/ide-inventory.json",
    ] {
        assert!(root.join(rel).exists(), "missing {rel}");
    }

    // 1. Offline locked build of ide/recovery
    let rec_dir = root.join("ide/recovery");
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
        "x build ide/recovery --offline --locked failed:\n{}\n{}",
        String::from_utf8_lossy(&b_rec.stdout),
        String::from_utf8_lossy(&b_rec.stderr)
    );
    for img in [
        "recovery.Permissions.xs",
        "recovery.Permissions.tools.json",
        "recovery.Archive.xs",
        "recovery.Archive.tools.json",
        "recovery.Inbox.xs",
        "recovery.Inbox.tools.json",
    ] {
        assert!(rec_out.join(img).exists(), "missing {img}");
    }

    // 2. Offline locked build of ide/controller and verify Configuration exposes `stamp`
    let ctrl_dir = root.join("ide/controller");
    let ctrl_out = dir.join("ctrl_out");
    let b_ctrl = run_x(
        &[
            "build",
            ctrl_dir.to_str().unwrap(),
            "--offline",
            "--locked",
            "--out",
            ctrl_out.to_str().unwrap(),
        ],
        &root,
    );
    assert!(
        b_ctrl.status.success(),
        "x build ide/controller --offline --locked failed:\n{}\n{}",
        String::from_utf8_lossy(&b_ctrl.stdout),
        String::from_utf8_lossy(&b_ctrl.stderr)
    );
    let cfg_tools = fs::read_to_string(ctrl_out.join("controller.Configuration.tools.json"))
        .expect("read controller.Configuration.tools.json");
    assert!(
        cfg_tools.contains("\"stamp\""),
        "controller.Configuration must expose stamp tool: {cfg_tools}"
    );

    // 3. Offline build of ide/x
    let ide_x = root.join("ide/x");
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
        "x build ide/x --offline failed:\n{}\n{}",
        String::from_utf8_lossy(&b_ide.stdout),
        String::from_utf8_lossy(&b_ide.stderr)
    );
    assert!(ide_out.join("xide.Studio.xs").exists());
    assert!(ide_out.join("xide.TimerView.xs").exists());

    // 4. Verify `x_agent --example supervise` compiles offline
    let sup = Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--offline",
            "-p",
            "x_agent",
            "--example",
            "supervise",
        ])
        .current_dir(&root)
        .output()
        .expect("failed to build x_agent supervise example");
    assert!(
        sup.status.success(),
        "cargo build --example supervise failed:\n{}",
        String::from_utf8_lossy(&sup.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}
