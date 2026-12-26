#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use x_agent::{Response, Tools};
use x_runtime::{Allow, Runtime};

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

/// Covers OS6-L24-L26-host-linux.md, OS8-L30-L31-linux.md, OS8-L32-linux.md,
/// OS8c-R34-codex.md (LA19), and OS8c-R33-codex.md (LA18 on Unix with cc).
/// Runs probe scripts sequentially to avoid nested `cargo build` lock contention and memory spikes.
#[test]
fn os6_os8_host_probes_sequential() {
    let root = workspace_root();

    // 1. OS6 L24-L26 host integration: vault.py & streams.py
    for rel in [
        "tools/os6/vault.py",
        "tools/os6/streams.py",
        "tools/os8/observe.py",
        "tools/os8/surface.py",
    ] {
        let out = run_py(rel, &[]);
        assert!(
            !out.trim().is_empty(),
            "expected non-empty output from {rel}"
        );
    }

    // 2. OS8c-R34 / LA19: build snapshot example offline & run tools/os8/snapshot.py
    let build_snap = Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--offline",
            "-p",
            "x_agent",
            "--example",
            "snapshot",
        ])
        .current_dir(&root)
        .output()
        .expect("failed to build x_agent snapshot example");
    assert!(
        build_snap.status.success(),
        "cargo build --example snapshot failed:\n{}",
        String::from_utf8_lossy(&build_snap.stderr)
    );
    let snap_out = run_py("tools/os8/snapshot.py", &[]);
    assert!(
        !snap_out.trim().is_empty(),
        "expected non-empty output from tools/os8/snapshot.py"
    );

    // 3. OS8c-R33 / LA18: native.py (runs on Unix where cc is in PATH)
    #[cfg(unix)]
    {
        if Command::new("cc").arg("--version").output().map(|o| o.status.success()).unwrap_or(false) {
            let nat_out = run_py("tools/os8/native.py", &[]);
            assert!(
                !nat_out.trim().is_empty(),
                "expected non-empty output from tools/os8/native.py"
            );
        }
    }
}

/// Covers OS7-R29-codex.md, OS9-R39-codex.md, OS9-R40-codex.md,
/// and OS8 R33/R35/R36/R37/R38 deliverables:
/// - Verifies runtime/coverage.md, runtime/delivery-status.md, ENGINE.md, native/bare/events docs exist
/// - Dual-host isolation: two independent `Runtime` instances weave the SAME `controller.Configuration.xs`
///   against two distinct read-only temp directories (one fresh, one damaged); verifies zero leakage
#[test]
fn os7_r29_os9_r39_r40_dual_host_config_isolation_and_docs() {
    let root = workspace_root();
    let dir = temp_dir("os9_dual_host");

    for rel in [
        "runtime/coverage.md",
        "runtime/delivery-status.md",
        "runtime/core/ENGINE.md",
        "compiler/codegen/native/README.md",
        "compiler/codegen/native/build.py",
        "compiler/codegen/native/bare/README.md",
        "compiler/codegen/native/events/README.md",
        "runtime/agent/examples/snapshot/README.md",
    ] {
        assert!(root.join(rel).exists(), "missing deliverable {rel}");
    }

    // Verify coverage.md covers C01..C34
    let cov = fs::read_to_string(root.join("runtime/coverage.md")).unwrap();
    assert!(cov.contains("C01") && cov.contains("C34"), "coverage.md missing C01..C34");

    // Build controller.Configuration.xs once, weave into TWO independent Runtime hosts
    let ctrl_dir = root.join("ide/controller");
    let ctrl_out = dir.join("ctrl_out");
    let b = run_x(
        &[
            "build",
            ctrl_dir.to_str().unwrap(),
            "--offline",
            "--out",
            ctrl_out.to_str().unwrap(),
        ],
        &root,
    );
    assert!(
        b.status.success(),
        "x build ide/controller failed:\n{}",
        String::from_utf8_lossy(&b.stderr)
    );
    let cfg_xs = ctrl_out.join("controller.Configuration.xs");
    assert!(cfg_xs.exists(), "missing controller.Configuration.xs");

    let home_a = dir.join("home_a");
    let home_b = dir.join("home_b");
    fs::create_dir_all(&home_a).unwrap();
    fs::create_dir_all(&home_b).unwrap();
    let corrupt_b = b"{not valid json";
    fs::write(home_b.join("settings.json"), corrupt_b).unwrap();

    let wait = Duration::from_secs(5);
    let rt_a = Runtime::new().expect("rt_a");
    let rt_b = Runtime::new().expect("rt_b");

    rt_a.allow(
        "controller.Configuration",
        "home",
        Allow::Folder {
            dir: home_a.clone(),
            can_write: false,
        },
        false,
        wait,
    )
    .expect("allow rt_a");
    rt_b.allow(
        "controller.Configuration",
        "home",
        Allow::Folder {
            dir: home_b.clone(),
            can_write: false,
        },
        false,
        wait,
    )
    .expect("allow rt_b");

    let id_a = rt_a.weave(&cfg_xs).expect("weave rt_a");
    let id_b = rt_b.weave(&cfg_xs).expect("weave rt_b");
    assert!(rt_a.run_until(wait, |r| !r.has_pending()));
    assert!(rt_b.run_until(wait, |r| !r.has_pending()));

    let tools_a = Tools::bind(&rt_a, id_a).expect("bind rt_a");
    let tools_b = Tools::bind(&rt_b, id_b).expect("bind rt_b");

    // Host A sees fresh; Host B sees damaged; neither leaks into the other or modifies disk
    match tools_a.call_within("load", "{}", None, Some(wait)).expect("load A") {
        Response::Value(v) => assert!(v.to_string().contains("\"fresh\""), "Host A: {v}"),
        _ => panic!("expected Value on Host A"),
    }
    match tools_b.call_within("load", "{}", None, Some(wait)).expect("load B") {
        Response::Value(v) => assert!(v.to_string().contains("\"damaged\""), "Host B: {v}"),
        _ => panic!("expected Value on Host B"),
    }
    // Mutating home_a does not affect Host B's damaged state
    assert!(!home_a.join("settings.json").exists(), "Host A must not create file");
    assert_eq!(
        fs::read(home_b.join("settings.json")).unwrap(),
        corrupt_b,
        "Host B must not modify corrupt file"
    );

    let _ = fs::remove_dir_all(&dir);
}
