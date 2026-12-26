#![cfg(target_arch = "x86_64")]

use std::path::PathBuf;
use std::process::Command;

fn workspace_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn python_bin() -> &'static str {
    if cfg!(windows) {
        "python"
    } else {
        "python3"
    }
}

fn run_py(rel_script: &str, extra_args: &[&str]) -> String {
    let root = workspace_root();
    let mut cmd = Command::new(python_bin());
    cmd.arg("-B").arg(rel_script).args(extra_args).current_dir(&root);
    let out = cmd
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

/// Covers OS3-streams-objects-linux.md (L14, including 197 timezone transition fix),
/// OS3-R14-codex.md, OS3-L16-linux.md, OS4-R17/L17, OS4-R18/L18, and OS4-R19/L19.
/// Runs the 5 probe scripts sequentially so nested `cargo build --offline` invocations
/// never contend on the target lock or spike memory in WSL.
#[test]
fn os3_os4_runtime_and_probes_sequential() {
    for rel in [
        "tools/os3/streams.py",
        "tools/os3/listings.py",
        "tools/os4/session.py",
        "tools/os4/network.py",
        "tools/os4/local.py",
    ] {
        let stdout = run_py(rel, &[]);
        assert!(
            !stdout.trim().is_empty(),
            "expected non-empty output from {rel}"
        );
    }
}
