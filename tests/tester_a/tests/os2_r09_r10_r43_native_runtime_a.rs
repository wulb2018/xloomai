#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use x_runtime::callbacks::{End, Reject};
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

/// Covers OS2-R10-codex.md (`Runtime::subscribe_callback` cross-thread post, stack copy,
/// bounds/full/overflow, revoke/take_end, cross-Runtime isolation) plus live Linux runs of
/// `runtime/core/native/verify.py` (R43), `dynamic.py` (R09), and `reverse.py` (R10).
#[test]
fn os2_r09_r10_r43_callbacks_and_native_verifiers() {
    let root = workspace_root();
    let dir = temp_dir("os2_r10");

    // Build a minimal active X strand so we have real StrandIds for subscribe_callback
    let src = dir.join("listener.x");
    fs::write(
        &src,
        r#"/// Minimal active strand for R10 callback subscription tests.
strand Listener @1 {
    /// Ping.
    tool ping() -> I64 {
        return 1
    }
}
"#,
    )
    .unwrap();
    let out_dir = dir.join("build");
    let b = Command::new(bin_path("x"))
        .args(["build", "--out", out_dir.to_str().unwrap(), src.to_str().unwrap()])
        .current_dir(&root)
        .output()
        .expect("build listener.x");
    assert!(b.status.success(), "build listener failed");
    let xs = out_dir.join("listener.Listener.xs");

    let wait = Duration::from_secs(2);
    let rt1 = Runtime::new().expect("rt1");
    let rt2 = Runtime::new().expect("rt2");
    let id1 = rt1.weave(&xs).expect("weave rt1");
    let id2 = rt2.weave(&xs).expect("weave rt2");
    assert!(rt1.run_until(wait, |r| !r.has_pending()));
    assert!(rt2.run_until(wait, |r| !r.has_pending()));

    // Invalid capacity rejected
    assert_eq!(rt1.subscribe_callback(id1, "cb", 0).err(), Some(Reject::Invalid));
    assert_eq!(rt1.subscribe_callback(id1, "cb", 65).err(), Some(Reject::Invalid));

    let mut sub1 = rt1.subscribe_callback(id1, "cb", 2).expect("subscribe rt1");
    let mut sub2 = rt2.subscribe_callback(id2, "cb", 2).expect("subscribe rt2");
    let tx1 = sub1.producer();

    // Push binary payload with NUL & high bytes, empty payload, and overflow (cap=2) from worker thread
    let worker = thread::spawn(move || {
        let mut stack_buf = [0x41u8, 0x00, 0xFF, 0x80];
        let r1 = tx1.post(&stack_buf);
        stack_buf.fill(0xAA);
        let r2 = tx1.post(&[]);
        let r3 = tx1.post(b"overflow");
        let r_big = tx1.post(&vec![0u8; 4097]);
        (r1, r2, r3, r_big)
    });
    let (r1, r2, r3, r_big) = worker.join().unwrap();
    assert_eq!(r1, Ok(()));
    assert_eq!(r2, Ok(()));
    assert_eq!(r3, Err(Reject::Full));
    assert_eq!(r_big, Err(Reject::Invalid));

    // rt2 is completely isolated from rt1
    assert_eq!(sub2.consume(|b| b.to_vec()), Ok(None));

    // Verify copied bytes on rt1
    assert_eq!(sub1.consume(|b| b.to_vec()), Ok(Some(vec![0x41, 0x00, 0xFF, 0x80])));
    assert_eq!(sub1.consume(|b| b.to_vec()), Ok(Some(vec![])));
    assert_eq!(sub1.consume(|b| b.to_vec()), Ok(None));

    // Revoke delivers single Stopped end
    sub1.revoke();
    assert_eq!(sub1.consume(|b| b.to_vec()), Err(Reject::Closed));
    assert_eq!(sub1.take_end(), Some(End::Stopped));
    assert_eq!(sub1.take_end(), None, "R10 terminal state delivered at most once");
    sub2.revoke();

    // On Linux (where cc/ar/python3 are always available), run R43 verify.py, R09 dynamic.py, R10 reverse.py
    #[cfg(unix)]
    if Command::new("cc").arg("--version").output().is_ok_and(|o| o.status.success()) {
        let x_bin = bin_path("x");
        if x_bin.exists() {
            // R43 HV1: header-only compile preflight for ledger_snapshot
            let v_ok = Command::new("python3")
                .args([
                    "-B",
                    root.join("runtime/core/native/verify.py").to_str().unwrap(),
                    root.join("spec/abi-examples/ledger.json").to_str().unwrap(),
                    "--x",
                    x_bin.to_str().unwrap(),
                    "--target",
                    "x86_64-unknown-linux-gnu",
                    "--module",
                    "ledger",
                    "--header",
                    root.join("tools/abi/embedded/ledger.h").to_str().unwrap(),
                    "--lifetime",
                    "call",
                    "--header-only",
                ])
                .current_dir(&root)
                .output()
                .expect("run verify.py");
            assert!(
                v_ok.status.success(),
                "R43 verify.py header-only failed:\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&v_ok.stdout),
                String::from_utf8_lossy(&v_ok.stderr)
            );

            // R43 HV4: reject non-call lifetime
            let v_bad = Command::new("python3")
                .args([
                    "-B",
                    root.join("runtime/core/native/verify.py").to_str().unwrap(),
                    root.join("spec/abi-examples/ledger.json").to_str().unwrap(),
                    "--x",
                    x_bin.to_str().unwrap(),
                    "--target",
                    "x86_64-unknown-linux-gnu",
                    "--module",
                    "ledger",
                    "--header",
                    root.join("tools/abi/embedded/ledger.h").to_str().unwrap(),
                    "--lifetime",
                    "session",
                    "--header-only",
                ])
                .current_dir(&root)
                .output()
                .expect("run verify.py bad lifetime");
            assert!(!v_bad.status.success(), "R43 verify.py must reject non-call lifetime");
        }

        for (script, extra) in [
            ("runtime/core/native/dynamic.py", vec!["trusted"]),
            ("runtime/core/native/dynamic.py", vec!["worker"]),
            ("runtime/core/native/reverse.py", vec![]),
        ] {
            let mut cmd = Command::new("python3");
            cmd.arg("-B").arg(root.join(script));
            for a in &extra {
                cmd.arg(a);
            }
            let out = cmd
                .current_dir(&root)
                .output()
                .unwrap_or_else(|e| panic!("failed to run {script} {extra:?}: {e}"));
            assert!(
                out.status.success(),
                "{script} {extra:?} failed:\nstdout: {}\nstderr: {}",
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }

    let _ = fs::remove_dir_all(&dir);
}
