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

/// Covers OS0-doctor-claude.md (D6) and tests/runner/offline.py:
/// - Positive: install dir with spaces -> ok=true, stage=done, echo=7, positive/negative expect line 5, skip=0
/// - Negative 1: missing xtest -> exit 1, stage=files
/// - Negative 2: x copied over xtest (same arch) -> passes doctor header check, fails at stage=test
#[test]
fn os0_doctor_d6_offline_runner_positive_and_negative() {
    let root = workspace_root();
    let dir = temp_dir("os0_offline_d6");
    let install = dir.join("x offline dist");
    fs::create_dir_all(&install).unwrap();

    let suffix = std::env::consts::EXE_SUFFIX;
    for tool in ["x", "xhost", "xtest"] {
        fs::copy(bin_path(tool), install.join(format!("{tool}{suffix}"))).unwrap();
    }

    let script = root.join("tests/runner/offline.py");

    // 1. Positive run in directory containing spaces
    let ok_out = Command::new(python_bin())
        .args(["-B", script.to_str().unwrap(), install.to_str().unwrap()])
        .current_dir(&dir)
        .output()
        .expect("run offline.py positive");
    assert!(
        ok_out.status.success(),
        "offline.py positive failed:\nSTDOUT:\n{}\nSTDERR:\n{}",
        String::from_utf8_lossy(&ok_out.stdout),
        String::from_utf8_lossy(&ok_out.stderr)
    );
    let doc: serde_json::Value =
        serde_json::from_slice(&ok_out.stdout).expect("parse offline.py JSON");
    assert_eq!(doc["ok"], true);
    assert_eq!(doc["stage"], "done");
    assert_eq!(doc["echo"], 7);
    assert_eq!(doc["controls"]["positive"], "pass");
    assert_eq!(doc["controls"]["negative"], "expect");
    assert_eq!(doc["controls"]["skip"], 0);
    assert_eq!(doc["doctor"]["xhost"], "header_match");
    assert_eq!(doc["doctor"]["xtest"], "header_match");

    // 2. Negative: missing xtest -> fails at stage=files
    let xtest_dst = install.join(format!("xtest{suffix}"));
    fs::remove_file(&xtest_dst).unwrap();
    let miss_out = Command::new(python_bin())
        .args(["-B", script.to_str().unwrap(), install.to_str().unwrap()])
        .current_dir(&dir)
        .output()
        .expect("run offline.py missing");
    assert_eq!(miss_out.status.code(), Some(1));
    let miss_doc: serde_json::Value = serde_json::from_slice(&miss_out.stdout).unwrap();
    assert_eq!(miss_doc["ok"], false);
    assert_eq!(miss_doc["stage"], "files");

    // 3. Negative: replace xtest with same-arch x -> passes doctor, fails at stage=test
    fs::copy(install.join(format!("x{suffix}")), &xtest_dst).unwrap();
    let swap_out = Command::new(python_bin())
        .args(["-B", script.to_str().unwrap(), install.to_str().unwrap()])
        .current_dir(&dir)
        .output()
        .expect("run offline.py swapped xtest");
    assert_eq!(swap_out.status.code(), Some(1));
    let swap_doc: serde_json::Value = serde_json::from_slice(&swap_out.stdout).unwrap();
    assert_eq!(swap_doc["ok"], false);
    assert_eq!(swap_doc["doctor"]["xtest"], "header_match");
    assert_eq!(swap_doc["stage"], "test");

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS7-recovery-claude.md (AC1-AC4 permissions.x), OS7-ide-timers-claude.md (IT7 TimerView),
/// OS7-ide-restore-claude.md (IR1-IR32), and OS7-config-claude.md (preferences.x):
/// - `ide/recovery/permissions.x` & `ide/controller/preferences.x` pass fmt --check, check, build --offline
/// - `ide/x` builds `xide.Studio.xs` and `xide.TimerView.xs`
/// - Live `xide.TimerView.inspect()` verifies:
///   - writable desk rejected
///   - missing timers.json returns read-only empty list without creating file
///   - corrupt timers.json returns err without modifying file
///   - conflicting running + same-id one-shot rejected
///   - valid running + periodic next item returns read-only view with `/定时已核对`
#[test]
fn os7_recovery_permissions_preferences_and_timer_view() {
    let root = workspace_root();
    let dir = temp_dir("os7_perm_timer");

    // 1. ide/recovery (includes new permissions.x)
    let rec_dir = root.join("ide/recovery");
    let perm_x = rec_dir.join("permissions.x");
    assert!(perm_x.exists(), "missing ide/recovery/permissions.x");
    assert!(
        run_x(&["fmt", "--check", perm_x.to_str().unwrap()], &root)
            .status
            .success(),
        "permissions.x fmt --check failed"
    );
    let rec_out = dir.join("rec_out");
    let b_rec = run_x(
        &[
            "build",
            rec_dir.to_str().unwrap(),
            "--offline",
            "--out",
            rec_out.to_str().unwrap(),
        ],
        &root,
    );
    assert!(
        b_rec.status.success(),
        "ide/recovery build failed:\n{}",
        String::from_utf8_lossy(&b_rec.stderr)
    );
    assert!(
        rec_out.join("recovery.Permissions.xs").exists(),
        "missing recovery.Permissions.xs"
    );

    // 2. ide/controller (includes new preferences.x)
    let ctrl_dir = root.join("ide/controller");
    let pref_x = ctrl_dir.join("preferences.x");
    assert!(pref_x.exists(), "missing ide/controller/preferences.x");
    assert!(
        run_x(&["fmt", "--check", pref_x.to_str().unwrap()], &root)
            .status
            .success(),
        "preferences.x fmt --check failed"
    );
    let ctrl_out = dir.join("ctrl_out");
    let b_ctrl = run_x(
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
        b_ctrl.status.success(),
        "ide/controller build failed:\n{}",
        String::from_utf8_lossy(&b_ctrl.stderr)
    );

    // 3. ide/x -> xide.TimerView.xs & xide.Studio.xs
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
        "ide/x build failed:\n{}",
        String::from_utf8_lossy(&b_ide.stderr)
    );
    let tv_xs = ide_out.join("xide.TimerView.xs");
    assert!(tv_xs.exists(), "missing xide.TimerView.xs");
    assert!(ide_out.join("xide.Studio.xs").exists(), "missing xide.Studio.xs");

    let wait = Duration::from_secs(5);

    // IT7-a: writable desk must be rejected by TimerView
    {
        let desk_rw = dir.join("desk_rw");
        fs::create_dir_all(&desk_rw).unwrap();
        let rt = Runtime::new().expect("Runtime::new");
        rt.allow(
            "xide.TimerView",
            "desk",
            Allow::Folder {
                dir: desk_rw.clone(),
                can_write: true,
            },
            false,
            wait,
        )
        .expect("allow desk rw");
        let id = rt.weave(&tv_xs).expect("weave TimerView rw");
        assert!(rt.run_until(wait, |r| !r.has_pending()));
        let tools = Tools::bind(&rt, id).expect("bind TimerView rw");
        match tools.call_within("inspect", "{}", None, Some(wait)).expect("inspect rw") {
            Response::Value(v) => assert!(v.get("err").is_some(), "writable desk must err: {v}"),
            _ => panic!("expected Value on writable desk"),
        }
    }

    // IT7-b: read-only desk: missing, corrupt, conflicting running, valid running
    {
        let desk_ro = dir.join("desk_ro");
        fs::create_dir_all(&desk_ro).unwrap();
        let rt = Runtime::new().expect("Runtime::new");
        rt.allow(
            "xide.TimerView",
            "desk",
            Allow::Folder {
                dir: desk_ro.clone(),
                can_write: false,
            },
            false,
            wait,
        )
        .expect("allow desk ro");
        let id = rt.weave(&tv_xs).expect("weave TimerView ro");
        assert!(rt.run_until(wait, |r| !r.has_pending()));
        let tools = Tools::bind(&rt, id).expect("bind TimerView ro");

        // Missing timers.json -> ok without creating file
        match tools.call_within("inspect", "{}", None, Some(wait)).expect("inspect missing") {
            Response::Value(v) => {
                let s = v["ok"].as_str().unwrap_or("");
                assert!(s.contains("[]"), "expected empty list on missing timers.json: {v}");
            }
            _ => panic!("expected Value on missing timers.json"),
        }
        assert!(!desk_ro.join("timers.json").exists(), "inspect must not create timers.json");

        // Corrupt timers.json -> err without modifying file
        let corrupt = b"{bad";
        fs::write(desk_ro.join("timers.json"), corrupt).unwrap();
        match tools.call_within("inspect", "{}", None, Some(wait)).expect("inspect corrupt") {
            Response::Value(v) => assert!(v.get("err").is_some(), "corrupt must err: {v}"),
            _ => panic!("expected Value on corrupt timers.json"),
        }
        assert_eq!(fs::read(desk_ro.join("timers.json")).unwrap(), corrupt);

        // Conflicting running + same-id one-shot -> err
        let conflict = serde_json::json!({
            "format": 2,
            "running": { "id": 100, "task": "ping", "due": 1000, "period": 0, "daily": "", "provider": "p", "model": "m" },
            "items": [
                { "id": 100, "task": "ping", "due": 1000, "period": 0, "daily": "", "provider": "p", "model": "m" }
            ]
        });
        fs::write(desk_ro.join("timers.json"), conflict.to_string()).unwrap();
        match tools.call_within("inspect", "{}", None, Some(wait)).expect("inspect conflict") {
            Response::Value(v) => assert!(v.get("err").is_some(), "conflict must err: {v}"),
            _ => panic!("expected Value on conflict timers.json"),
        }

        // Valid running + periodic next item -> ok with /定时已核对
        let valid = serde_json::json!({
            "format": 2,
            "running": { "id": 100, "task": "ping", "due": 1000, "period": 1, "daily": "", "provider": "p", "model": "m" },
            "items": [
                { "id": 100, "task": "ping", "due": 61000, "period": 1, "daily": "", "provider": "p", "model": "m" }
            ]
        });
        fs::write(desk_ro.join("timers.json"), valid.to_string()).unwrap();
        match tools.call_within("inspect", "{}", None, Some(wait)).expect("inspect valid") {
            Response::Value(v) => {
                let s = v["ok"].as_str().unwrap_or("");
                assert!(
                    s.contains("/定时已核对 100 1000"),
                    "expected /定时已核对 100 1000 in output: {v}"
                );
            }
            _ => panic!("expected Value on valid timers.json"),
        }
    }

    let _ = fs::remove_dir_all(&dir);
}
