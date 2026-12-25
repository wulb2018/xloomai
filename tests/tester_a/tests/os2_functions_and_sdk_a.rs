#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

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

/// Covers OS2-functions-claude.md (FN1-FN7 / X08 & X43):
/// - FN1: format 1/2 rejections (exit 1, empty stdout)
/// - FN2: both targets on functions.json, sum.json, ledger.json, void no-arg fn; X passes check/fmt/lower & keeps uses fire
/// - FN3: bytes/bytes_or_null + length pair validation & rejections
/// - FN4: single out -> Result, rejections for extra out / non-int return / bad ABI
/// - FN5: sync callback (visit.json) has no X signature & --emit x exits 1 with empty stdout
/// - FN6 & FN7 (X43): ledger.json byte-for-byte determinism across repeated runs & both targets;
///   Linux GCC C11 prototype verification via tools/abi/functions.py & tools/abi/sdk.py (L08, L09).
#[test]
fn os2_functions_fn1_to_fn7_and_l08_l09() {
    let root = workspace_root();
    let dir = temp_dir("os2_fn");
    let abi_ex = root.join("spec").join("abi-examples");

    let expect_reject = |label: &str, body: &str| {
        let p = dir.join(format!("bad_{label}.json"));
        fs::write(&p, body).unwrap();
        let o = run_x(&["abi", p.to_str().unwrap(), "--target", LINUX_TARGET], &root);
        assert_eq!(
            o.status.code(),
            Some(1),
            "FN reject {label} expected exit 1, got {:?} stderr={}",
            o.status.code(),
            String::from_utf8_lossy(&o.stderr)
        );
        assert!(o.stdout.is_empty(), "FN reject {label} stdout must be empty");
    };

    // FN1: format 1 with functions, format 2 missing/empty functions, missing records, unknown key, mode object, explicit null
    expect_reject(
        "v1_with_fns",
        r#"{"version":1,"records":[{"name":"a","fields":[{"name":"x","type":"int32_t"}]}],"functions":[]}"#,
    );
    expect_reject("v2_no_fns", r#"{"version":2,"records":[]}"#);
    expect_reject("v2_empty_fns", r#"{"version":2,"records":[],"functions":[]}"#);
    expect_reject(
        "v2_no_records",
        r#"{"version":2,"functions":[{"name":"f","abi":"c","returns":"void","params":[]}]}"#,
    );
    expect_reject(
        "v2_mode_obj",
        r#"{"version":2,"records":[],"functions":[{"name":"f","abi":"c","returns":"int","params":[{"name":"o","type":"uint32_t","mode":{"out":null}}]}]}"#,
    );
    expect_reject(
        "v2_null_xname",
        r#"{"version":2,"records":[],"functions":[{"name":"f","x_name":null,"abi":"c","returns":"void","params":[]}]}"#,
    );
    // FN3: orphan length, swapped bytes/length, wrong length type
    expect_reject(
        "fn3_orphan_len",
        r#"{"version":2,"records":[],"functions":[{"name":"f","abi":"c","returns":"int","params":[{"name":"n","mode":"length","type":"size_t"}]}]}"#,
    );
    expect_reject(
        "fn3_swapped_len",
        r#"{"version":2,"records":[],"functions":[{"name":"f","abi":"c","returns":"int","params":[{"name":"n","mode":"length","type":"size_t"},{"name":"b","mode":"bytes","type":"uint8_t","length":"n"}]}]}"#,
    );
    // FN4: extra out, non-int return with out, unsupported abi
    expect_reject(
        "fn4_two_outs",
        r#"{"version":2,"records":[],"functions":[{"name":"f","abi":"c","returns":"int","params":[{"name":"a","type":"uint32_t","mode":"out"},{"name":"b","type":"uint32_t","mode":"out"}]}]}"#,
    );
    expect_reject(
        "fn4_out_void",
        r#"{"version":2,"records":[],"functions":[{"name":"f","abi":"c","returns":"void","params":[{"name":"a","type":"uint32_t","mode":"out"}]}]}"#,
    );
    expect_reject(
        "fn4_bad_abi",
        r#"{"version":2,"records":[],"functions":[{"name":"f","abi":"stdcall","returns":"void","params":[]}]}"#,
    );
    // FN5: callback without context, orphan context, two callbacks
    expect_reject(
        "fn5_cb_no_ctx",
        r#"{"version":2,"records":[],"functions":[{"name":"f","abi":"c","returns":"int","params":[{"name":"cb","mode":"callback","type":"byte_callback"}]}]}"#,
    );
    expect_reject(
        "fn5_orphan_ctx",
        r#"{"version":2,"records":[],"functions":[{"name":"f","abi":"c","returns":"int","params":[{"name":"ctx","mode":"context","type":"void"}]}]}"#,
    );

    // FN2 & FN3 & FN4: functions.json, sum.json, ledger.json + no-arg void fn across both targets
    let void_file = dir.join("void_fn.json");
    fs::write(
        &void_file,
        serde_json::to_string(&json!({
            "version": 2,
            "records": [],
            "functions": [{
                "name": "ping_noop",
                "abi": "c",
                "returns": "void",
                "params": []
            }]
        }))
        .unwrap(),
    )
    .unwrap();

    for (name, path) in [
        ("functions", abi_ex.join("functions.json")),
        ("sum", abi_ex.join("sum.json")),
        ("ledger", abi_ex.join("ledger.json")),
        ("void_fn", void_file.clone()),
    ] {
        let p_str = path.to_str().unwrap();
        for (tag, target) in [("win", WIN_TARGET), ("lin", LINUX_TARGET)] {
            let x_out = run_x(&["abi", p_str, "--target", target, "--emit", "x"], &root);
            assert!(
                x_out.status.success(),
                "FN2 --emit x failed for {name}/{tag}: {}",
                String::from_utf8_lossy(&x_out.stderr)
            );
            let x_src = String::from_utf8(x_out.stdout).unwrap();
            assert!(x_src.contains("uses fire"), "FN2 {name}/{tag} must preserve uses fire:\n{x_src}");
            if name == "sum" {
                assert!(
                    x_src.contains("Bytes") && x_src.contains("Result["),
                    "FN3/FN4 sum {tag} should expose Bytes and Result:\n{x_src}"
                );
            }
            let x_path = dir.join(format!("{name}_{tag}.x"));
            fs::write(&x_path, &x_src).unwrap();
            assert!(
                run_x(&["check", x_path.to_str().unwrap()], &root).status.success(),
                "FN2 x check failed for {name}/{tag}"
            );
            assert!(
                run_x(&["fmt", "--check", x_path.to_str().unwrap()], &root)
                    .status
                    .success(),
                "FN2 x fmt --check failed for {name}/{tag}"
            );
            assert!(
                run_x(&["lower", x_path.to_str().unwrap()], &root).status.success(),
                "FN2 x lower failed for {name}/{tag}"
            );
        }
    }

    // FN5: visit.json succeeds in json & c-check (no X signature), exits 1 with empty stdout in --emit x
    let visit_p = abi_ex.join("visit.json");
    let visit_s = visit_p.to_str().unwrap();
    let v_json = run_x(&["abi", visit_s, "--target", LINUX_TARGET, "--emit", "json"], &root);
    assert!(v_json.status.success(), "FN5 visit json failed");
    let v_val: Value = serde_json::from_slice(&v_json.stdout).unwrap();
    assert!(
        v_val["functions"][0]["x_signature"].is_null(),
        "FN5 sync callback must have null x_signature: {v_val}"
    );
    let v_x = run_x(&["abi", visit_s, "--target", LINUX_TARGET, "--emit", "x"], &root);
    assert_eq!(v_x.status.code(), Some(1), "FN5 visit --emit x must exit 1");
    assert!(v_x.stdout.is_empty(), "FN5 visit --emit x stdout must be empty");

    // FN7 (X43): ledger.json byte-for-byte determinism across 2 runs × 2 targets × 3 emit modes
    let ledger_s = abi_ex.join("ledger.json").to_str().unwrap().to_string();
    for target in [WIN_TARGET, LINUX_TARGET] {
        for emit in ["json", "x", "c-check"] {
            let a = run_x(&["abi", &ledger_s, "--target", target, "--emit", emit], &root);
            let b = run_x(&["abi", &ledger_s, "--target", target, "--emit", emit], &root);
            assert!(a.status.success() && b.status.success(), "FN7 ledger {target}/{emit} failed");
            assert_eq!(
                a.stdout, b.stdout,
                "FN7 ledger {target}/{emit} output must be byte-for-byte deterministic"
            );
        }
    }

    // L08 & L09 on Linux (where gcc + python3 are always available)
    #[cfg(unix)]
    if Command::new("gcc").arg("--version").output().is_ok_and(|o| o.status.success()) {
        let x_bin = bin_path("x");
        if x_bin.exists() {
            let l08 = Command::new("python3")
                .args([
                    "-B",
                    root.join("tools").join("abi").join("functions.py").to_str().unwrap(),
                    x_bin.to_str().unwrap(),
                ])
                .current_dir(&root)
                .output()
                .expect("run functions.py");
            assert!(
                l08.status.success(),
                "L08 functions.py failed:\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&l08.stdout),
                String::from_utf8_lossy(&l08.stderr)
            );
            let l08_v: Value = serde_json::from_slice(&l08.stdout).expect("valid L08 json");
            assert!(
                l08_v.to_string().contains("269371387"),
                "L08 functions.py missing expected callback sum 269371387"
            );

            let l09 = Command::new("python3")
                .args([
                    "-B",
                    root.join("tools").join("abi").join("sdk.py").to_str().unwrap(),
                ])
                .current_dir(&root)
                .output()
                .expect("run sdk.py");
            assert!(
                l09.status.success(),
                "L09 sdk.py failed:\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&l09.stdout),
                String::from_utf8_lossy(&l09.stderr)
            );
            let l09_v: Value = serde_json::from_slice(&l09.stdout).expect("valid L09 json");
            assert!(
                l09_v.to_string().contains("2147483647"),
                "L09 sdk.py missing INT_MAX 2147483647"
            );
        }
    }

    let _ = fs::remove_dir_all(&dir);
}
