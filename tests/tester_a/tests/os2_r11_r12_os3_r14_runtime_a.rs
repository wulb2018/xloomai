#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use x_agent::{Response, Tools};
use x_runtime::{Console, Runtime};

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

/// Covers OS3-R14-codex.md (`Runtime::allow_console`, `Runtime::allow_clock`, `revoke_local`,
/// `LocalDrain`, `consoles`/`clocks` snapshots, virtual-time rejection) and on Linux runs
/// OS2-R11 (`runtime/core/native/sqlite/run.py`) and OS2-R12 (`runtime/core/native/watch.py`).
#[test]
fn os3_r14_console_clock_and_os2_r11_r12_native_runs() {
    let root = workspace_root();
    let dir = temp_dir("os3_r14");

    // 1. OS3-R14: Build spec/examples/console.x
    let ex = root.join("spec/examples/console.x");
    let out_dir = dir.join("build");
    let b = run_x(&["build", "--out", out_dir.to_str().unwrap(), ex.to_str().unwrap()], &root);
    assert!(
        b.status.success(),
        "R14 build console.x failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );
    let xs = out_dir.join("console.Console.xs");
    let wait = Duration::from_secs(5);

    // Virtual-time runtime rejects allow_console and allow_clock
    let vrt = Runtime::for_test().expect("virtual rt");
    assert!(
        vrt.allow_clock("console.Console", "clock", Vec::new(), wait).is_err(),
        "R14 virtual-time runtime must reject allow_clock"
    );
    assert!(
        vrt.allow_console("console.Console", "console", Console::default(), wait)
            .is_err(),
        "R14 virtual-time runtime must reject allow_console"
    );

    // Real Runtime with redirected temp output file
    let out_file = dir.join("console_out.bin");
    let file = fs::File::create_new(&out_file).expect("create temp output");
    let rt = Runtime::new().expect("rt");
    rt.allow_console(
        "console.Console",
        "console",
        Console {
            output: Some(file),
            ..Default::default()
        },
        wait,
    )
    .expect("R14 allow_console");
    rt.allow_clock("console.Console", "clock", Vec::new(), wait)
        .expect("R14 allow_clock");

    let id = rt.weave(&xs).expect("R14 weave Console");
    assert!(
        rt.run_until(wait, |r| !r.has_pending()),
        "R14 Console activation timed out"
    );
    let tools = Tools::bind(&rt, id).expect("R14 bind tools");
    let resp = tools
        .call_within("announce", "{}", None, Some(wait))
        .expect("R14 call announce");
    match resp {
        Response::Value(v) => {
            assert!(
                v.to_string().contains('2'),
                "R14 announce should return ok(2) for redirected 'X\\n', got: {v}"
            );
        }
        Response::Draft(_) => panic!("unexpected draft"),
    }

    // Revoke both console & clock, verify LocalDrain + snapshots drop to 0
    let d_con = rt.revoke_local("console.Console", "console", Duration::ZERO);
    let d_clk = rt.revoke_local("console.Console", "clock", Duration::ZERO);
    assert!(d_con.wait(wait), "R14 console drain failed");
    assert!(d_clk.wait(wait), "R14 clock drain failed");
    let snap = rt.resource_snapshot();
    assert_eq!(snap.consoles.work, 0, "R14 consoles.work must be 0");
    assert_eq!(snap.clocks.work, 0, "R14 clocks.work must be 0");

    // Verify exact redirected bytes ("X\n") without interactive prefix
    assert_eq!(
        fs::read(&out_file).unwrap(),
        b"X\n",
        "R14 redirected console output must be exact 'X\\n'"
    );

    // 2. OS2-R11 (SQLite) & OS2-R12 (Watch) live end-to-end runs on Linux
    #[cfg(unix)]
    if Command::new("cc").arg("--version").output().is_ok_and(|o| o.status.success()) {
        for script in [
            "runtime/core/native/sqlite/run.py",
            "runtime/core/native/watch.py",
        ] {
            let out = Command::new("python3")
                .args(["-B", root.join(script).to_str().unwrap()])
                .current_dir(&root)
                .output()
                .unwrap_or_else(|e| panic!("failed to run {script}: {e}"));
            assert!(
                out.status.success(),
                "{script} failed:\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    let _ = fs::remove_dir_all(&dir);
}
