#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::Value;
use x_agent::{Response, Tools};
use x_runtime::{Environment, Runtime, Startup};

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

/// Covers OS3-R13-codex.md (`Runtime::allow_environment` with real X `startup_info.x`),
/// OS5-R41-codex.md (`runtime/core/desktop/probe.py`),
/// OS7-R45-codex.md (`runtime/core/recovery/journal.py`),
/// and OS1-L05/L07 (`tools/os1/mixed-{windows,linux}.json`).
#[test]
fn os3_r13_env_os5_r41_desktop_os7_r45_journal_and_mixed_snapshots() {
    let root = workspace_root();
    let dir = temp_dir("os3_5_7_rt");
    let py = if cfg!(windows) { "python" } else { "python3" };

    // 1. OS3-R13: build spec/examples/startup_info.x, allow_environment, call, revoke_local + drain
    let ex = root.join("spec/examples/startup_info.x");
    let out_dir = dir.join("build");
    let b = run_x(&["build", "--out", out_dir.to_str().unwrap(), ex.to_str().unwrap()], &root);
    assert!(
        b.status.success(),
        "R13 build startup_info.x failed: {}",
        String::from_utf8_lossy(&b.stderr)
    );
    let xs = out_dir.join("startup_info.Startup.xs");
    let wait = Duration::from_secs(5);

    let rt = Runtime::new().expect("rt");
    let env = Environment {
        startup: Some(Startup {
            args: vec!["report".into(), "".into()],
            cwd: dir.clone(),
        }),
        variables: vec![("APP_MODE".into(), Some("local".into())), ("APP_TAG".into(), None)],
        directories: vec![("temp".into(), Some(dir.clone()))],
        version: None,
    };
    rt.allow_environment("startup_info.Startup", "env", env, wait)
        .expect("R13 allow_environment");
    let id = rt.weave(&xs).expect("R13 weave Startup");
    assert!(
        rt.run_until(wait, |r| !r.has_pending()),
        "R13 Startup activation timed out"
    );
    let tools = Tools::bind(&rt, id).expect("R13 bind tools");
    let resp = tools
        .call_within("location", "{}", None, Some(wait))
        .expect("R13 call location");
    match resp {
        Response::Value(v) => {
            let s = v.to_string();
            assert!(
                s.contains("os3_5_7_rt"),
                "R13 location should return configured cwd display: {s}"
            );
        }
        Response::Draft(_) => panic!("unexpected draft"),
    }
    let drain = rt.revoke_local("startup_info.Startup", "env", Duration::ZERO);
    assert!(drain.wait(wait), "R13 LocalDrain must complete");
    assert_eq!(rt.resource_snapshot().environments.work, 0);

    // 2. OS7-R45: run runtime/core/recovery/journal.py live on both Windows and Linux
    let journal = Command::new(py)
        .args(["-B", root.join("runtime/core/recovery/journal.py").to_str().unwrap()])
        .current_dir(&root)
        .output()
        .expect("run recovery/journal.py");
    assert!(
        journal.status.success(),
        "R45 journal.py failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&journal.stdout),
        String::from_utf8_lossy(&journal.stderr)
    );

    // 3. OS5-R41: run runtime/core/desktop/probe.py (and headless check on Linux)
    let desk = Command::new(py)
        .args(["-B", root.join("runtime/core/desktop/probe.py").to_str().unwrap()])
        .current_dir(&root)
        .output()
        .expect("run desktop/probe.py");
    // Exit 0 (desktop present) or 2 (no_desktop in headless CI) are both valid defined outcomes
    assert!(
        matches!(desk.status.code(), Some(0) | Some(2)),
        "R41 desktop/probe.py unexpected exit {:?}:\nstdout: {}\nstderr: {}",
        desk.status.code(),
        String::from_utf8_lossy(&desk.stdout),
        String::from_utf8_lossy(&desk.stderr)
    );
    #[cfg(unix)]
    {
        let headless = Command::new("python3")
            .env_remove("DISPLAY")
            .env_remove("WAYLAND_DISPLAY")
            .env_remove("DBUS_SESSION_BUS_ADDRESS")
            .args(["-B", root.join("runtime/core/desktop/probe.py").to_str().unwrap()])
            .current_dir(&root)
            .output()
            .expect("run headless desktop/probe.py");
        assert_eq!(
            headless.status.code(),
            Some(2),
            "R41 headless Linux must exit 2 (no_desktop), got {:?} stdout={}",
            headless.status.code(),
            String::from_utf8_lossy(&headless.stdout)
        );
    }

    // 4. OS1-L05/L07: verify tools/os1/mixed-{windows,linux}.json snapshots
    for snap in ["tools/os1/mixed-windows.json", "tools/os1/mixed-linux.json"] {
        let v: Value = serde_json::from_str(&fs::read_to_string(root.join(snap)).unwrap()).unwrap();
        assert!(v.is_object(), "L05/L07 {snap} must be valid JSON object");
    }

    let _ = fs::remove_dir_all(&dir);
}
