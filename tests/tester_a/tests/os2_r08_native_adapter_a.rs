#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::PathBuf;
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

/// Covers OS2-R08-codex.md:
/// - Offline `runtime/core/native/generate.py` for both Windows and Linux targets:
///   produces sample.x, adapter.xir, adapter.rs, adapter.c; generated sample.x passes x check & x lower;
///   rejects callback manifest (visit.json) and already-existing output directory.
/// - On Linux (where cc/ar/python3 are present), runs `runtime/core/native/demo.py` end-to-end.
#[test]
fn os2_r08_native_adapter_generator_and_demo() {
    let root = workspace_root();
    let dir = temp_dir("os2_r08");
    let py = if cfg!(windows) { "python" } else { "python3" };
    let x_bin = bin_path("x");
    let gen_py = root.join("runtime/core/native/generate.py");
    let funcs_json = root.join("spec/abi-examples/functions.json");
    let visit_json = root.join("spec/abi-examples/visit.json");

    // Verify generate.py for both targets
    for (tag, target) in [
        ("win", "x86_64-pc-windows-msvc"),
        ("lin", "x86_64-unknown-linux-gnu"),
    ] {
        let out_dir = dir.join(format!("gen_{tag}"));
        let o = Command::new(py)
            .args([
                "-B",
                gen_py.to_str().unwrap(),
                funcs_json.to_str().unwrap(),
                "--x",
                x_bin.to_str().unwrap(),
                "--target",
                target,
                "--module",
                "sample",
                "--header",
                "reference.h",
                "--out",
                out_dir.to_str().unwrap(),
            ])
            .current_dir(&root)
            .output()
            .expect("run generate.py");
        assert!(
            o.status.success(),
            "R08 generate.py ({tag}) failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );

        let sample_x = out_dir.join("sample.x");
        assert!(sample_x.exists(), "R08 missing sample.x");
        assert!(out_dir.join("adapter.xir").exists(), "R08 missing adapter.xir");
        assert!(out_dir.join("adapter.rs").exists(), "R08 missing adapter.rs");
        assert!(out_dir.join("adapter.c").exists(), "R08 missing adapter.c");

        let chk = Command::new(&x_bin)
            .args(["check", sample_x.to_str().unwrap()])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(chk.status.success(), "R08 generated sample.x ({tag}) failed x check");

        let low = Command::new(&x_bin)
            .args(["lower", sample_x.to_str().unwrap()])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(low.status.success(), "R08 generated sample.x ({tag}) failed x lower");

        // Re-running into existing out_dir must fail
        let dup = Command::new(py)
            .args([
                "-B",
                gen_py.to_str().unwrap(),
                funcs_json.to_str().unwrap(),
                "--x",
                x_bin.to_str().unwrap(),
                "--target",
                target,
                "--module",
                "sample",
                "--header",
                "reference.h",
                "--out",
                out_dir.to_str().unwrap(),
            ])
            .current_dir(&root)
            .output()
            .unwrap();
        assert!(
            !dup.status.success(),
            "R08 generate.py must reject already-existing --out dir"
        );
    }

    // Reject callback manifest (visit.json)
    let bad_out = dir.join("gen_visit");
    let bad = Command::new(py)
        .args([
            "-B",
            gen_py.to_str().unwrap(),
            visit_json.to_str().unwrap(),
            "--x",
            x_bin.to_str().unwrap(),
            "--target",
            "x86_64-unknown-linux-gnu",
            "--module",
            "bad",
            "--header",
            "reference.h",
            "--out",
            bad_out.to_str().unwrap(),
        ])
        .current_dir(&root)
        .output()
        .unwrap();
    assert!(!bad.status.success(), "R08 generate.py must reject callback declarations");

    // End-to-end demo.py on Linux (where cc/ar are always available; Windows requires VS Dev Shell)
    #[cfg(unix)]
    if Command::new("cc").arg("--version").output().is_ok_and(|o| o.status.success()) {
        let demo = Command::new("python3")
            .args([
                "-B",
                root.join("runtime/core/native/demo.py").to_str().unwrap(),
            ])
            .current_dir(&root)
            .output()
            .expect("run native demo.py");
        assert!(
            demo.status.success(),
            "R08 native demo.py failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&demo.stdout),
            String::from_utf8_lossy(&demo.stderr)
        );
    }

    let _ = fs::remove_dir_all(&dir);
}
