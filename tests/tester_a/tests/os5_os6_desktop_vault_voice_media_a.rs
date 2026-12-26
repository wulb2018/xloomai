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

fn run_py(rel_script: &str, extra_args: &[&str]) -> String {
    let root = workspace_root();
    let out = Command::new(python_bin())
        .arg("-B")
        .arg(rel_script)
        .args(extra_args)
        .current_dir(&root)
        .output()
        .unwrap_or_else(|e| panic!("failed to run {rel_script}: {e}"));
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(
        out.status.success(),
        "{rel_script} failed (status={:?}):\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}",
        out.status.code()
    );
    stdout
}

/// Covers OS5-gui-claude.md (X22), OS5-web-claude.md (X23),
/// OS5-R22-codex.md, OS5-R23-codex.md, and OS5-L22-L23-linux.md:
/// - `spec/examples/notebook.x` & `spec/examples/pages/` pass fmt --check, check, build
/// - Desktop provider files exist under `runtime/core/desktop/`
/// - `tools/os5/desktop.py` verifies platform library entry points and real X editor/pages contracts
#[test]
fn os5_gui_web_examples_and_desktop_probe() {
    let root = workspace_root();
    let dir = temp_dir("os5_gui_web");

    // X22: notebook.x
    let nb = root.join("spec/examples/notebook.x");
    let nb_s = nb.to_str().unwrap();
    assert!(run_x(&["fmt", "--check", nb_s], &root).status.success(), "notebook.x fmt");
    assert!(run_x(&["check", nb_s], &root).status.success(), "notebook.x check");
    let out_nb = dir.join("out_nb");
    assert!(
        run_x(&["build", "--out", out_nb.to_str().unwrap(), nb_s], &root)
            .status
            .success(),
        "notebook.x build"
    );

    // X23: pages/
    let pages_dir = root.join("spec/examples/pages");
    let pages_x = pages_dir.join("pages.x");
    assert!(
        run_x(&["fmt", "--check", pages_x.to_str().unwrap()], &root)
            .status
            .success(),
        "pages.x fmt"
    );
    assert!(
        run_x(&["check", pages_dir.to_str().unwrap()], &root)
            .status
            .success(),
        "pages check"
    );
    let out_pages = dir.join("out_pages");
    assert!(
        run_x(
            &[
                "build",
                pages_dir.to_str().unwrap(),
                "--offline",
                "--out",
                out_pages.to_str().unwrap(),
            ],
            &root
        )
        .status
        .success(),
        "pages build"
    );

    // R22 & R23 desktop provider sources
    for rel in [
        "runtime/core/desktop/GUI.md",
        "runtime/core/desktop/Web.md",
        "runtime/core/desktop/Native.cs",
        "runtime/core/desktop/Web.cs",
        "runtime/core/desktop/native.py",
        "runtime/core/desktop/web.py",
        "runtime/core/desktop/bridge.js",
    ] {
        assert!(root.join(rel).exists(), "missing {rel}");
    }

    // L22/L23: tools/os5/desktop.py (cross-platform: Windows + Linux WSL)
    let stdout = run_py("tools/os5/desktop.py", &[]);
    let doc: serde_json::Value =
        serde_json::from_str(stdout.trim()).expect("parse desktop.py JSON");
    assert!(
        stdout.contains("true"),
        "expected desktop.py contract checks to pass: {doc}"
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS6-vault-claude.md (X24), OS6-voice-claude.md (X25), OS6-media-claude.md (X26),
/// OS6-R24-codex.md, OS6-R25-codex.md, and OS6-L24-L26-linux.md:
/// - `spec/examples/profile.x`, `dictation.x`, `viewer.x` pass fmt --check, check, lower, build
/// - `tools/os6/policies.py` verifies migration=8, audio=ok, preview=ok on both Windows and Linux
#[test]
fn os6_vault_voice_media_examples_and_policies_probe() {
    let root = workspace_root();
    let dir = temp_dir("os6_examples");

    for name in ["profile.x", "dictation.x", "viewer.x"] {
        let p = root.join("spec/examples").join(name);
        let ps = p.to_str().unwrap();
        assert!(run_x(&["fmt", "--check", ps], &root).status.success(), "{name} fmt");
        assert!(run_x(&["check", ps], &root).status.success(), "{name} check");
        assert!(run_x(&["lower", ps], &root).status.success(), "{name} lower");
        let out_d = dir.join(name.replace('.', "_"));
        let b = run_x(&["build", "--out", out_d.to_str().unwrap(), ps], &root);
        assert!(
            b.status.success(),
            "{name} build failed:\n{}\n{}",
            String::from_utf8_lossy(&b.stdout),
            String::from_utf8_lossy(&b.stderr)
        );
    }

    // L24-L26: tools/os6/policies.py (cross-platform: Windows + Linux WSL)
    let stdout = run_py("tools/os6/policies.py", &[]);
    assert!(
        stdout.contains("migration=8")
            && stdout.contains("audio=ok")
            && stdout.contains("preview=ok"),
        "unexpected policies.py output:\n{stdout}"
    );

    let _ = fs::remove_dir_all(&dir);
}
