#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use x_agent::{Response, Tools};
use x_runtime::graphics::Compute;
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

/// Covers OS0-doctor-claude.md (X04 D1-D3) & spec/support.md:
/// - Isolated install dir with x, xhost, xtest: `x doctor` & `x doctor --json` -> exit 0, header_match, executed=false
/// - Missing neighbor (even with target/debug in PATH) -> exit 1, missing
/// - Short file -> truncated, 512 zero bytes -> header_mismatch, directory -> not_file
/// - Invalid/duplicate args -> exit 2
#[test]
fn os0_doctor_d1_to_d3_install_dir_and_headers() {
    let dir = temp_dir("os0_doctor");
    let install = dir.join("install");
    let other_cwd = dir.join("other");
    fs::create_dir_all(&install).unwrap();
    fs::create_dir_all(&other_cwd).unwrap();

    let suffix = std::env::consts::EXE_SUFFIX;
    for tool in ["x", "xhost", "xtest"] {
        let src = bin_path(tool);
        let dst = install.join(format!("{tool}{suffix}"));
        fs::copy(&src, &dst).unwrap_or_else(|e| panic!("copy {src:?} -> {dst:?}: {e}"));
    }

    let x_copy = install.join(format!("x{suffix}"));
    let xhost_copy = install.join(format!("xhost{suffix}"));

    // D1: human-readable & --json from another cwd
    let human = Command::new(&x_copy)
        .arg("doctor")
        .current_dir(&other_cwd)
        .output()
        .expect("run x doctor");
    assert_eq!(human.status.code(), Some(0), "x doctor should exit 0");
    let human_out = String::from_utf8_lossy(&human.stdout);
    assert!(
        human_out.contains("header_match"),
        "expected header_match in human output:\n{human_out}"
    );

    let json_out = Command::new(&x_copy)
        .args(["doctor", "--json"])
        .current_dir(&other_cwd)
        .output()
        .expect("run x doctor --json");
    assert_eq!(json_out.status.code(), Some(0), "x doctor --json should exit 0");
    let doc: serde_json::Value =
        serde_json::from_slice(&json_out.stdout).expect("parse doctor JSON");
    assert_eq!(doc["version"], 1);
    let expected_target = if cfg!(windows) {
        "x86_64-pc-windows-msvc"
    } else {
        "x86_64-unknown-linux-gnu"
    };
    assert_eq!(doc["target"], expected_target);
    assert_eq!(doc["executed"], false);
    assert_eq!(doc["xhost"], "header_match");
    assert_eq!(doc["xtest"], "header_match");

    // D2: missing neighbor (even if real target/debug is in PATH)
    fs::remove_file(&xhost_copy).unwrap();
    let real_bin_dir = bin_path("x").parent().unwrap().to_path_buf();
    let sep = if cfg!(windows) { ";" } else { ":" };
    let path_env = format!(
        "{}{sep}{}",
        real_bin_dir.display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let miss = Command::new(&x_copy)
        .args(["doctor", "--json"])
        .env("PATH", &path_env)
        .current_dir(&other_cwd)
        .output()
        .expect("run x doctor missing");
    assert_eq!(miss.status.code(), Some(1), "missing xhost must exit 1");
    let miss_doc: serde_json::Value = serde_json::from_slice(&miss.stdout).unwrap();
    assert_eq!(miss_doc["xhost"], "missing");
    assert_eq!(miss_doc["xtest"], "header_match");

    // D2: truncated (<64 bytes)
    fs::write(&xhost_copy, b"MZ\x00\x00").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&xhost_copy, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let trunc = Command::new(&x_copy)
        .args(["doctor", "--json"])
        .current_dir(&other_cwd)
        .output()
        .unwrap();
    assert_eq!(trunc.status.code(), Some(1));
    let trunc_doc: serde_json::Value = serde_json::from_slice(&trunc.stdout).unwrap();
    assert_eq!(trunc_doc["xhost"], "truncated");

    // D2: 512 zero bytes -> header_mismatch
    fs::write(&xhost_copy, vec![0u8; 512]).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&xhost_copy, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let zero = Command::new(&x_copy)
        .args(["doctor", "--json"])
        .current_dir(&other_cwd)
        .output()
        .unwrap();
    assert_eq!(zero.status.code(), Some(1));
    let zero_doc: serde_json::Value = serde_json::from_slice(&zero.stdout).unwrap();
    assert_eq!(zero_doc["xhost"], "header_mismatch");

    // D2: directory -> not_file
    fs::remove_file(&xhost_copy).unwrap();
    fs::create_dir(&xhost_copy).unwrap();
    let not_file = Command::new(&x_copy)
        .args(["doctor", "--json"])
        .current_dir(&other_cwd)
        .output()
        .unwrap();
    assert_eq!(not_file.status.code(), Some(1));
    let nf_doc: serde_json::Value = serde_json::from_slice(&not_file.stdout).unwrap();
    assert_eq!(nf_doc["xhost"], "not_file");

    // D3: bad / duplicate args -> exit 2
    for bad_args in [&["doctor", "--bogus"][..], &["doctor", "--json", "--json"][..]] {
        let bad = Command::new(&x_copy)
            .args(bad_args)
            .current_dir(&other_cwd)
            .output()
            .unwrap();
        assert_eq!(
            bad.status.code(),
            Some(2),
            "expected exit 2 for {bad_args:?}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS7-config-claude.md (ide/controller) and OS7-inbox-claude.md (ide/recovery):
/// - Builds all 6 `ide/controller` strands and both `ide/recovery` strands offline
/// - Runs `controller.Configuration.xs` in `Runtime` with read-only Folder:
///   empty dir -> fresh, corrupt JSON -> damaged (untouched)
#[test]
fn os7_controller_and_recovery_build_and_live_config() {
    let root = workspace_root();
    let dir = temp_dir("os7_ctrl_rec");

    // Build ide/controller (6 images)
    let ctrl_dir = root.join("ide/controller");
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
        "x build ide/controller failed:\n{}\n{}",
        String::from_utf8_lossy(&b_ctrl.stdout),
        String::from_utf8_lossy(&b_ctrl.stderr)
    );
    for img in [
        "controller.Configuration.xs",
        "controller.Editor.xs",
        "controller.Access.xs",
        "controller.Updates.xs",
        "controller.Dictate.xs",
        "controller.Listener.xs",
    ] {
        assert!(ctrl_out.join(img).exists(), "missing {img}");
    }

    // Build ide/recovery (Inbox & Archive)
    let rec_dir = root.join("ide/recovery");
    let rec_out = dir.join("rec_out");
    assert!(
        run_x(&["check", rec_dir.to_str().unwrap()], &root)
            .status
            .success(),
        "x check ide/recovery failed"
    );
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
        "x build ide/recovery failed:\n{}\n{}",
        String::from_utf8_lossy(&b_rec.stdout),
        String::from_utf8_lossy(&b_rec.stderr)
    );
    assert!(rec_out.join("recovery.Inbox.xs").exists(), "missing recovery.Inbox.xs");
    assert!(
        rec_out.join("recovery.Archive.xs").exists(),
        "missing recovery.Archive.xs"
    );

    // Live CF1/CF3 check on controller.Configuration.xs
    let cfg_home = dir.join("cfg_home");
    fs::create_dir_all(&cfg_home).unwrap();
    let wait = Duration::from_secs(5);
    let rt = Runtime::new().expect("Runtime::new");
    rt.allow(
        "controller.Configuration",
        "home",
        Allow::Folder {
            dir: cfg_home.clone(),
            can_write: false,
        },
        false,
        wait,
    )
    .expect("allow home");

    let cfg_xs = ctrl_out.join("controller.Configuration.xs");
    let id = rt.weave(&cfg_xs).expect("weave controller.Configuration.xs");
    assert!(rt.run_until(wait, |r| !r.has_pending()));
    let tools = Tools::bind(&rt, id).expect("Tools::bind");

    // Missing settings.json -> fresh
    let fresh = tools
        .call_within("load", "{}", None, Some(wait))
        .expect("load fresh");
    match fresh {
        Response::Value(v) => {
            let s = v.to_string();
            assert!(s.contains("\"fresh\""), "expected fresh on empty dir, got: {s}");
        }
        _ => panic!("expected Value on fresh load"),
    }

    // Corrupt settings.json -> damaged, file untouched
    let bad_bytes = b"{broken json";
    fs::write(cfg_home.join("settings.json"), bad_bytes).unwrap();
    let dmg = tools
        .call_within("load", "{}", None, Some(wait))
        .expect("load damaged");
    match dmg {
        Response::Value(v) => {
            let s = v.to_string();
            assert!(s.contains("\"damaged\""), "expected damaged on corrupt json, got: {s}");
        }
        _ => panic!("expected Value on damaged load"),
    }
    assert_eq!(
        fs::read(cfg_home.join("settings.json")).unwrap(),
        bad_bytes,
        "damaged settings.json must not be modified"
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS8b-R32-codex.md (`Runtime::allow_compute`, `Compute::new(None)`, `Compute::software()`),
/// OS6-R26, OS7-R27, OS7-R28, OS8a-R30, OS8b-R31 docs & single-need XIR regression (dffa31d):
/// - `orbit.Squares.xs` with `Compute::new(None)` -> ok(false), with `Compute::software()` -> ok(true)
/// - Single-need strands (`std.admin.Inspector@1` alone, `std.voice.Audio@1` alone) build cleanly
#[test]
fn os8_r32_compute_and_single_need_xir_providers() {
    let root = workspace_root();
    let dir = temp_dir("os8_r32_compute");

    // Verify all new R26/R27/R28/R30/R31/R32 runtime docs exist
    for rel in [
        "spec/support.md",
        "runtime/core/desktop/Media.md",
        "runtime/core/desktop/media.py",
        "runtime/core/RELEASE.md",
        "runtime/core/LAUNCHER.md",
        "runtime/core/ADMIN.md",
        "runtime/core/DEVICES.md",
        "runtime/core/GRAPHICS.md",
    ] {
        assert!(root.join(rel).exists(), "missing {rel}");
    }

    // Build orbit.x -> orbit.Squares.xs
    let orbit_x = root.join("spec/examples/orbit.x");
    let out_orbit = dir.join("orbit_out");
    let b = run_x(
        &[
            "build",
            "--out",
            out_orbit.to_str().unwrap(),
            orbit_x.to_str().unwrap(),
        ],
        &root,
    );
    assert!(
        b.status.success(),
        "x build orbit.x failed:\n{}\n{}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );
    let squares_xs = out_orbit.join("orbit.Squares.xs");
    assert!(squares_xs.exists(), "missing orbit.Squares.xs");

    let wait = Duration::from_secs(5);

    // 1. Compute::new(None) -> probe returns none -> Squares.verify returns ok(false)
    {
        let rt = Runtime::new().expect("Runtime::new");
        rt.allow_compute(
            "orbit.Squares",
            "compute",
            Compute::new(None).expect("Compute::new"),
            wait,
        )
        .expect("allow_compute None");
        let id = rt.weave(&squares_xs).expect("weave orbit.Squares.xs");
        assert!(rt.run_until(wait, |r| !r.has_pending()));
        let tools = Tools::bind(&rt, id).expect("Tools::bind");
        let resp = tools
            .call_within("verify", "{}", None, Some(wait))
            .expect("verify none");
        match resp {
            Response::Value(v) => assert_eq!(v["ok"], false, "expected ok(false): {v}"),
            _ => panic!("expected Value for Compute::new(None)"),
        }
    }

    // 2. Compute::software() -> dispatches square kernel -> Squares.verify returns ok(true)
    {
        let rt = Runtime::new().expect("Runtime::new");
        rt.allow_compute("orbit.Squares", "compute", Compute::software(), wait)
            .expect("allow_compute software");
        let id = rt.weave(&squares_xs).expect("weave orbit.Squares.xs");
        assert!(rt.run_until(wait, |r| !r.has_pending()));
        let tools = Tools::bind(&rt, id).expect("Tools::bind");
        let resp = tools
            .call_within("verify", "{}", None, Some(wait))
            .expect("verify software");
        match resp {
            Response::Value(v) => assert_eq!(v["ok"], true, "expected ok(true): {v}"),
            _ => panic!("expected Value for Compute::software()"),
        }
    }

    // 3. Single-need XIR regression (OS8a-R30 & OS8b-pulse/playback 2adb501):
    // Strand needing ONLY std.admin.Inspector@1 or ONLY std.voice.Audio@1 builds cleanly
    let solo_admin = dir.join("solo_admin.x");
    fs::write(
        &solo_admin,
        r#"use std.admin

/// 仅只读查看。
strand SoloInspector @1 {
    need insp: admin.Inspector@1

    /// 读取一次快照。
    tool ping() -> Bool {
        return true
    }
}
"#,
    )
    .unwrap();
    let out_admin = dir.join("solo_admin_out");
    assert!(
        run_x(
            &[
                "build",
                "--out",
                out_admin.to_str().unwrap(),
                solo_admin.to_str().unwrap()
            ],
            &root
        )
        .status
        .success(),
        "solo std.admin.Inspector@1 strand failed to build"
    );

    let solo_audio = dir.join("solo_audio.x");
    fs::write(
        &solo_audio,
        r#"use std.voice

/// 仅播放音频。
strand SoloAudio @1 {
    need audio: voice.Audio@1

    /// 检查单键音频。
    tool ping() -> Bool {
        return true
    }
}
"#,
    )
    .unwrap();
    let out_audio = dir.join("solo_audio_out");
    assert!(
        run_x(
            &[
                "build",
                "--out",
                out_audio.to_str().unwrap(),
                solo_audio.to_str().unwrap()
            ],
            &root
        )
        .status
        .success(),
        "solo std.voice.Audio@1 strand failed to build"
    );

    let _ = fs::remove_dir_all(&dir);
}
