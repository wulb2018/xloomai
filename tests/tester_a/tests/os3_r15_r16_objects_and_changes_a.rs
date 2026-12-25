#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use x_agent::{Response, Tools};
use x_files::objects::{Rights, Root};
use x_runtime::Runtime;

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

fn b64_encode(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity((data.len() + 2) / 3 * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let n = (b0 << 16) | (b1 << 8) | b2;
        out.push(TABLE[((n >> 18) & 63) as usize] as char);
        out.push(TABLE[((n >> 12) & 63) as usize] as char);
        out.push(if chunk.len() > 1 { TABLE[((n >> 6) & 63) as usize] as char } else { '=' });
        out.push(if chunk.len() > 2 { TABLE[(n & 63) as usize] as char } else { '=' });
    }
    out
}

fn os_string_json(name: &str) -> serde_json::Value {
    #[cfg(windows)]
    {
        let units: Vec<u16> = name.encode_utf16().collect();
        serde_json::json!({ "windows": { "units": units } })
    }
    #[cfg(not(windows))]
    {
        serde_json::json!({ "linux": { "data": b64_encode(name.as_bytes()) } })
    }
}

/// Covers OS3-R15-codex.md:
/// - `spec/examples/save.x` builds cleanly and runs against `Runtime::allow_files`
/// - First publish, overwrite publish, invalid name rejection, disk content verification
/// - `allow_directory` binding, revoke_local + drain cleanup
#[test]
fn os3_r15_save_example_publish_overwrite_invalid_and_revoke() {
    let root = workspace_root();
    let dir = temp_dir("os3_r15_save");
    let out_dir = dir.join("out");
    let granted = dir.join("granted");
    fs::create_dir_all(&granted).unwrap();

    let save_x = root.join("spec").join("examples").join("save.x");
    let build = run_x(
        &["build", "--out", out_dir.to_str().unwrap(), save_x.to_str().unwrap()],
        &root,
    );
    assert!(
        build.status.success(),
        "x build save.x failed:\n{}\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let xs_path = out_dir.join("save.Save.xs");
    assert!(xs_path.exists(), "missing save.Save.xs");

    let wait = Duration::from_secs(5);
    let rt = Runtime::new().expect("Runtime::new");
    let rights = Rights {
        write: true,
        ..Rights::default()
    };
    rt.allow_files(
        "save.Save",
        "files",
        Root::directory(&granted, rights).expect("Root::directory"),
        wait,
    )
    .expect("allow_files");

    let id = rt.weave(&xs_path).expect("weave save.Save.xs");
    assert!(rt.run_until(wait, |r| !r.has_pending()));
    let tools = Tools::bind(&rt, id).expect("Tools::bind");

    let assert_published = |label: &str, v: &serde_json::Value| {
        if v.get("ok").is_some() {
            return;
        }
        #[cfg(windows)]
        {
            // On Windows, directory FlushFileBuffers with durable=true may return ERROR_ACCESS_DENIED (5)
            // after the file is already synced and atomically visible; see runtime/core/objects.md.
            let ev = &v["err"]["publish_failed"]["cause"]["evidence"];
            assert_eq!(
                ev["file_synced"], true,
                "{label}: expected file_synced=true, got: {v}"
            );
            assert_eq!(
                ev["visible"], true,
                "{label}: expected visible=true, got: {v}"
            );
            return;
        }
        #[cfg(not(windows))]
        panic!("expected ok(Publication) on {label}, got: {v}");
    };

    // 1. First publish
    let args1 = serde_json::json!({
        "name": os_string_json("note.txt"),
        "data": b64_encode(b"hello world v1"),
    })
    .to_string();
    let resp1 = tools
        .call_within("save", &args1, None, Some(wait))
        .expect("save v1 call");
    match resp1 {
        Response::Value(v) => assert_published("v1", &v),
        _ => panic!("expected Value on v1"),
    }
    assert_eq!(fs::read(granted.join("note.txt")).unwrap(), b"hello world v1");

    // 2. Overwrite publish
    let args2 = serde_json::json!({
        "name": os_string_json("note.txt"),
        "data": b64_encode(b"updated content v2!"),
    })
    .to_string();
    let resp2 = tools
        .call_within("save", &args2, None, Some(wait))
        .expect("save v2 call");
    match resp2 {
        Response::Value(v) => assert_published("v2", &v),
        _ => panic!("expected Value on v2"),
    }
    assert_eq!(
        fs::read(granted.join("note.txt")).unwrap(),
        b"updated content v2!"
    );

    // 3. Invalid name (hidden / path traversal) rejected cleanly
    let args_bad = serde_json::json!({
        "name": os_string_json("../escape.txt"),
        "data": b64_encode(b"nope"),
    })
    .to_string();
    let resp_bad = tools
        .call_within("save", &args_bad, None, Some(wait))
        .expect("save bad name call");
    match resp_bad {
        Response::Value(v) => {
            assert!(
                v.get("err").is_some(),
                "expected err on invalid name, got: {v}"
            );
        }
        _ => panic!("expected Value on bad name"),
    }
    assert!(!dir.join("escape.txt").exists(), "escape file must not exist");

    // 4. Revoke files authority and verify strand deactivates / subsequent save is rejected
    let drain = rt.revoke_local("save.Save", "files", wait);
    assert!(drain.wait(wait), "drain should complete cleanly");

    let args3 = serde_json::json!({
        "name": os_string_json("after_revoke.txt"),
        "data": b64_encode(b"blocked"),
    })
    .to_string();
    assert!(
        tools.call_within("save", &args3, None, Some(wait)).is_err(),
        "expected call failure after revoking files"
    );
    assert!(
        !granted.join("after_revoke.txt").exists(),
        "file must not be created after revoke"
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS3-R16-codex.md:
/// - `spec/examples/monitor.x` builds and runs against `Runtime::allow_changes`
/// - Quiet directory returns `ok(quiet)`
/// - Live file creation during `observe()` returns `ok(difference(...))` with added entry
/// - `revoke_local` + drain cleanly stops watching
#[test]
fn os3_r16_monitor_example_quiet_live_change_and_revoke() {
    let root = workspace_root();
    let dir = temp_dir("os3_r16_monitor");
    let out_dir = dir.join("out");
    let watched = dir.join("watched");
    fs::create_dir_all(&watched).unwrap();

    let monitor_x = root.join("spec").join("examples").join("monitor.x");
    let build = run_x(
        &["build", "--out", out_dir.to_str().unwrap(), monitor_x.to_str().unwrap()],
        &root,
    );
    assert!(
        build.status.success(),
        "x build monitor.x failed:\n{}\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let xs_path = out_dir.join("monitor.Monitor.xs");
    assert!(xs_path.exists(), "missing monitor.Monitor.xs");

    let wait = Duration::from_secs(5);
    let rt = Runtime::new().expect("Runtime::new");
    rt.allow_changes(
        "monitor.Monitor",
        "feed",
        Root::directory(&watched, Rights::default()).expect("Root::directory"),
        wait,
    )
    .expect("allow_changes");

    let id = rt.weave(&xs_path).expect("weave monitor.Monitor.xs");
    assert!(rt.run_until(wait, |r| !r.has_pending()));
    let tools = Tools::bind(&rt, id).expect("Tools::bind");

    // 1. Quiet directory -> Observation.quiet
    let quiet = tools
        .call_within("observe", "{}", None, Some(Duration::from_secs(5)))
        .expect("observe quiet");
    match quiet {
        Response::Value(v) => {
            let s = v.to_string();
            assert!(
                s.contains("\"quiet\""),
                "expected ok(quiet) on idle dir, got: {s}"
            );
        }
        _ => panic!("expected Value on quiet observe"),
    }

    // 2. Create a file while observe() is running -> Observation.difference
    let watched_clone = watched.clone();
    let writer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(180));
        fs::write(watched_clone.join("alpha.txt"), b"changed").unwrap();
    });

    let live = tools
        .call_within("observe", "{}", None, Some(Duration::from_secs(5)))
        .expect("observe live change");
    writer.join().unwrap();

    match live {
        Response::Value(v) => {
            let s = v.to_string();
            assert!(
                s.contains("\"difference\"") && s.contains("\"added\""),
                "expected ok(difference) with added entry, got: {s}"
            );
        }
        _ => panic!("expected Value on live observe"),
    }

    // 3. Revoke changes authority and verify drain and strand deactivation
    let drain = rt.revoke_local("monitor.Monitor", "feed", wait);
    assert!(drain.wait(wait), "changes drain should complete cleanly");

    assert!(
        tools.call_within("observe", "{}", None, Some(wait)).is_err(),
        "expected call failure after revoking feed"
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS2-integration-linux.md (L10-L12) & OS3-streams-objects-linux.md (L14-L15):
/// - Validates cross-platform invariants in `tools/abi/integration-windows.json` and `integration-linux.json`
/// - Verifies `tools/os3/objects.py` and `tools/os3/streams.py` scripts exist
/// - Executes `tools/os3/objects.py` on Windows to verify L15 object-based file races, lock, pin, traversal, and publish
#[test]
fn os2_l10_l12_integration_records_and_os3_l15_objects() {
    let root = workspace_root();

    // L10-L12: integration-windows.json & integration-linux.json invariants
    let win_json: serde_json::Value = serde_json::from_slice(
        &fs::read(root.join("tools/abi/integration-windows.json"))
            .expect("read integration-windows.json"),
    )
    .expect("parse integration-windows.json");
    let lin_json: serde_json::Value = serde_json::from_slice(
        &fs::read(root.join("tools/abi/integration-linux.json"))
            .expect("read integration-linux.json"),
    )
    .expect("parse integration-linux.json");

    for (label, doc) in [("windows", &win_json), ("linux", &lin_json)] {
        assert_eq!(doc["callbacks"]["actions"], 12, "{label} callbacks.actions");
        assert_eq!(doc["callbacks"]["statuses"], 14, "{label} callbacks.statuses");
        assert_eq!(doc["callbacks"]["end"]["live"], 0, "{label} callbacks.end.live");
        assert_eq!(doc["callbacks"]["blocked"], true, "{label} callbacks.blocked");
        assert_eq!(doc["sqlite"]["symbols"], 25, "{label} sqlite.symbols");
        assert_eq!(doc["sqlite"]["rows"], 5, "{label} sqlite.rows");
        assert_eq!(doc["sqlite"]["states"], 8, "{label} sqlite.states");
        assert_eq!(
            doc["sqlite"]["errors"],
            serde_json::json!([2067, 2067, 5, 5]),
            "{label} sqlite.errors"
        );
        assert_eq!(
            doc["watch"]["rescan"],
            serde_json::json!(["loss", "truncated"]),
            "{label} watch.rescan"
        );
        assert_eq!(doc["watch"]["drained"], true, "{label} watch.drained");
    }
    assert_eq!(
        win_json["callbacks"]["trace"], lin_json["callbacks"]["trace"],
        "callback trace must match across Windows and Linux"
    );
    assert_eq!(win_json["watch"]["target"], "x86_64-pc-windows-msvc");
    assert_eq!(lin_json["watch"]["target"], "x86_64-unknown-linux-gnu");

    // L14-L15 scripts presence
    assert!(root.join("tools/os3/streams.py").exists());
    assert!(root.join("tools/os3/streams.rs").exists());
    assert!(root.join("tools/os3/objects.py").exists());
    assert!(root.join("tools/os3/objects.rs").exists());

    // L15: execute tools/os3/objects.py on Windows (WSL uses separate CARGO_TARGET_DIR and 9p /mnt/e)
    #[cfg(windows)]
    {
        let out = Command::new("python")
            .args(["-B", "tools/os3/objects.py"])
            .current_dir(&root)
            .output()
            .expect("failed to execute python tools/os3/objects.py");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            out.status.success(),
            "tools/os3/objects.py failed:\nSTDOUT:\n{stdout}\nSTDERR:\n{stderr}"
        );
        let report: serde_json::Value =
            serde_json::from_str(stdout.trim()).expect("parse objects.py JSON output");
        assert_eq!(report["system"], "windows");
        assert_eq!(report["lock"], "ResourceBusy");
        assert_eq!(report["pinned"], true);
        assert_eq!(report["traversal"], "refused");
        let pub_evidence = report["publish"].as_str().unwrap_or("");
        assert!(
            pub_evidence.contains("visible") || pub_evidence.contains("published"),
            "unexpected publish evidence: {pub_evidence}"
        );
    }
}
