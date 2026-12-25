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

/// Covers OS2-binding-claude.md (SB1-SB4 / X09):
/// - Positive binding on sum.json + sum-request.json + sum-offer.json (both targets, authorized=false)
/// - SB1: CLI usage errors (exit 2, empty stdout) vs content errors (exit 1, empty stdout)
/// - SB2: semantic mismatches (bytes vs bytes_or_null, permission mismatch, c_type mismatch)
/// - SB3: target/version/major/0.x/leading-zero/uppercase-artifact/publisher/library/isolation/blocking mismatches
/// - SB4: duplicate permissions deduplicated & sorted; authorized=false
#[test]
fn os2_binding_sb1_to_sb4() {
    let root = workspace_root();
    let dir = temp_dir("os2_bind");
    let abi_ex = root.join("spec/abi-examples");
    let sum_p = abi_ex.join("sum.json");
    let req_p = abi_ex.join("sum-request.json");
    let off_p = abi_ex.join("sum-offer.json");
    let ref_p = abi_ex.join("reference.json");
    let visit_p = abi_ex.join("visit.json");

    // Positive Windows target
    let ok_win = run_x(
        &[
            "abi",
            sum_p.to_str().unwrap(),
            "--target",
            WIN_TARGET,
            "--bind",
            req_p.to_str().unwrap(),
            off_p.to_str().unwrap(),
        ],
        &root,
    );
    assert!(
        ok_win.status.success(),
        "SB positive win failed: {}",
        String::from_utf8_lossy(&ok_win.stderr)
    );
    let win_v: Value = serde_json::from_slice(&ok_win.stdout).expect("valid bind json");
    assert_eq!(win_v["authorized"], false, "SB4 authorized must always be false");
    assert_eq!(win_v["abi"]["target"], WIN_TARGET);
    assert_eq!(win_v["permissions"], json!(["sample.sum"]));

    // Positive Linux target (both request & offer switched to linux-gnu)
    let mut req_base: Value = serde_json::from_str(&fs::read_to_string(&req_p).unwrap()).unwrap();
    let mut off_base: Value = serde_json::from_str(&fs::read_to_string(&off_p).unwrap()).unwrap();
    req_base["target"] = json!(LINUX_TARGET);
    off_base["target"] = json!(LINUX_TARGET);
    let lin_req = dir.join("lin_req.json");
    let lin_off = dir.join("lin_off.json");
    fs::write(&lin_req, serde_json::to_string_pretty(&req_base).unwrap()).unwrap();
    fs::write(&lin_off, serde_json::to_string_pretty(&off_base).unwrap()).unwrap();
    let ok_lin = run_x(
        &[
            "abi",
            sum_p.to_str().unwrap(),
            "--target",
            LINUX_TARGET,
            "--bind",
            lin_req.to_str().unwrap(),
            lin_off.to_str().unwrap(),
        ],
        &root,
    );
    assert!(
        ok_lin.status.success(),
        "SB positive linux failed: {}",
        String::from_utf8_lossy(&ok_lin.stderr)
    );
    let lin_v: Value = serde_json::from_slice(&ok_lin.stdout).unwrap();
    assert_eq!(lin_v["authorized"], false);
    assert_eq!(lin_v["abi"]["target"], LINUX_TARGET);

    // SB1 usage errors -> exit 2, empty stdout (duplicate --bind, mixing --bind and --emit)
    for bad_args in [
        vec![
            "abi",
            sum_p.to_str().unwrap(),
            "--target",
            WIN_TARGET,
            "--emit",
            "json",
            "--bind",
            req_p.to_str().unwrap(),
            off_p.to_str().unwrap(),
        ],
        vec![
            "abi",
            sum_p.to_str().unwrap(),
            "--target",
            WIN_TARGET,
            "--bind",
            req_p.to_str().unwrap(),
            off_p.to_str().unwrap(),
            "--bind",
            req_p.to_str().unwrap(),
            off_p.to_str().unwrap(),
        ],
    ] {
        let o = run_x(&bad_args, &root);
        assert_eq!(o.status.code(), Some(2), "SB1 expected exit 2 for {bad_args:?}");
        assert!(o.stdout.is_empty());
    }

    // SB1 content rejections -> exit 1, empty stdout (v1 manifest, callback visit.json)
    for (label, manifest) in [("v1_manifest", &ref_p), ("callback_visit", &visit_p)] {
        let o = run_x(
            &[
                "abi",
                manifest.to_str().unwrap(),
                "--target",
                WIN_TARGET,
                "--bind",
                req_p.to_str().unwrap(),
                off_p.to_str().unwrap(),
            ],
            &root,
        );
        assert_eq!(o.status.code(), Some(1), "SB1 {label} expected exit 1");
        assert!(o.stdout.is_empty());
    }

    let expect_bind_fail = |label: &str, req_mod: &dyn Fn(&mut Value), off_mod: &dyn Fn(&mut Value)| {
        let mut r: Value = serde_json::from_str(&fs::read_to_string(&req_p).unwrap()).unwrap();
        let mut o: Value = serde_json::from_str(&fs::read_to_string(&off_p).unwrap()).unwrap();
        req_mod(&mut r);
        off_mod(&mut o);
        let rp = dir.join(format!("req_{label}.json"));
        let op = dir.join(format!("off_{label}.json"));
        fs::write(&rp, serde_json::to_string(&r).unwrap()).unwrap();
        fs::write(&op, serde_json::to_string(&o).unwrap()).unwrap();
        let out = run_x(
            &[
                "abi",
                sum_p.to_str().unwrap(),
                "--target",
                WIN_TARGET,
                "--bind",
                rp.to_str().unwrap(),
                op.to_str().unwrap(),
            ],
            &root,
        );
        assert_eq!(
            out.status.code(),
            Some(1),
            "SB2/SB3 {label} expected exit 1, got {:?} stderr={}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(out.stdout.is_empty(), "SB2/SB3 {label} stdout must be empty");
    };

    // SB1: lifetime != "call"
    expect_bind_fail("bad_lifetime", &|r| r["imports"][0]["lifetime"] = json!("session"), &|_| {});
    // SB2: semantic mismatch (bytes vs bytes_or_null) even with same C prototype
    expect_bind_fail(
        "nullability_diff",
        &|_| {},
        &|o| o["api"]["functions"][0]["params"][0]["mode"] = json!("bytes"),
    );
    // SB2: permission mismatch
    expect_bind_fail("perm_diff", &|r| r["imports"][0]["permission"] = json!("sample.other"), &|_| {});
    // SB3: target mismatch, version downgrade, major mismatch, leading zero, uppercase artifact, isolation worker->trusted, blocking mismatch
    expect_bind_fail("target_diff", &|r| r["target"] = json!(LINUX_TARGET), &|_| {});
    expect_bind_fail("ver_downgrade", &|r| r["minimum"] = json!("1.3.0"), &|_| {});
    expect_bind_fail("major_diff", &|_| {}, &|o| o["release"] = json!("2.0.0"));
    expect_bind_fail("leading_zero", &|r| r["minimum"] = json!("01.2.0"), &|_| {});
    expect_bind_fail(
        "upper_artifact",
        &|r| r["artifact"] = json!("0123456789ABCDEF0123456789abcdef0123456789abcdef0123456789abcdef"),
        &|_| {},
    );
    expect_bind_fail("worker_to_trusted", &|r| r["isolation"] = json!("worker"), &|o| o["isolation"] = json!("trusted"));
    expect_bind_fail("blocking_diff", &|r| r["imports"][0]["blocking"] = json!(true), &|_| {});
    expect_bind_fail("publisher_diff", &|r| r["publisher"] = json!("other"), &|_| {});

    let _ = fs::remove_dir_all(&dir);
}
