#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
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

fn run_x(args: &[&str], cwd: &Path) -> std::process::Output {
    Command::new(bin_path("x"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to execute x")
}

/// Covers OS1-filter (X07), OS3-streams (X14), OS3-files (X15), OS3-changes (X16),
/// OS4-sessions (X17), OS4-net (X18), and OS4-ipc (X19):
/// - All new spec examples and abi-example packages pass x check, x fmt --check, x lower, x build
/// - X18 negative X0480 network permission checks (unpermitted net.Tcp/Listener/Udp/Resolver/Server)
///   and user-defined Tcp interface exemption
/// - X14 std.io scatter/gather/copy_from & std.time monotonic deadline via `x test`
#[test]
fn os1_os3_os4_examples_netperm_and_streams_stdlib() {
    let root = workspace_root();
    let dir = temp_dir("os1_3_4_ex");

    // 1. All new single-file examples: check, fmt --check, lower, build
    for rel in [
        "spec/examples/filter.x",
        "spec/examples/console.x",
        "spec/examples/scatter.x",
        "spec/examples/save.x",
        "spec/examples/changes.x",
        "spec/examples/monitor.x",
        "spec/examples/exchange.x",
        "spec/examples/mapped.x",
    ] {
        let p = root.join(rel);
        let s = p.to_str().unwrap();
        let chk = run_x(&["check", s], &root);
        assert!(chk.status.success(), "{rel} check failed: {}", String::from_utf8_lossy(&chk.stdout));
        let fmt = run_x(&["fmt", "--check", s], &root);
        assert!(fmt.status.success(), "{rel} fmt --check failed: {}", String::from_utf8_lossy(&fmt.stderr));
        let low = run_x(&["lower", s], &root);
        assert!(low.status.success(), "{rel} lower failed: {}", String::from_utf8_lossy(&low.stderr));
        let o = dir.join(format!("out_{}", p.file_stem().unwrap().to_string_lossy()));
        let b = run_x(&["build", "--out", o.to_str().unwrap(), s], &root);
        assert!(b.status.success(), "{rel} build failed: {}", String::from_utf8_lossy(&b.stderr));
    }

    // 2. New multi-file packages: half_close, win_com, linux_dbus
    for rel in [
        "spec/examples/half_close",
        "spec/abi-examples/win_com",
        "spec/abi-examples/linux_dbus",
    ] {
        let p = root.join(rel);
        let s = p.to_str().unwrap();
        let chk = run_x(&["check", s], &root);
        assert!(chk.status.success(), "{rel} check failed: {}", String::from_utf8_lossy(&chk.stdout));
        let low_out = dir.join(format!("low_{}", p.file_name().unwrap().to_string_lossy()));
        let low = run_x(&["lower", "--out", low_out.to_str().unwrap(), s], &root);
        assert!(low.status.success(), "{rel} lower failed: {}", String::from_utf8_lossy(&low.stderr));
    }

    // 3. X18 negative: unpermitted net.Tcp@1 / net.Listener@1 / net.Udp@1 / net.Resolver@1 / net.Server@1 -> X0480
    for iface in ["Tcp", "Listener", "Udp", "Resolver", "Server"] {
        let f = dir.join(format!("unperm_{iface}.x"));
        fs::write(
            &f,
            format!(
                r#"use std.net
/// Unpermitted {iface}.
strand Bad{iface} @1 {{
    need n: net.{iface}@1
    /// Ping.
    tool ping() -> I64 {{
        return 0
    }}
}}
"#
            ),
        )
        .unwrap();
        let o = run_x(&["check", f.to_str().unwrap()], &root);
        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert!(
            !o.status.success() && combined.contains("X0480"),
            "X18 unpermitted net.{iface}@1 must report X0480, got:\n{combined}"
        );
    }

    // X18: user-defined interface named Tcp must NOT trigger X0480
    let custom_tcp = dir.join("custom_tcp.x");
    fs::write(
        &custom_tcp,
        r#"/// Custom user interface named Tcp.
pub interface Tcp @1 {
    /// Ping.
    fn ping() -> I64
}
/// Strand using custom Tcp.
strand CustomClient @1 {
    need n: Tcp@1
    /// Call ping.
    tool go() -> I64 {
        return n.ping()
    }
}
"#,
    )
    .unwrap();
    assert!(
        run_x(&["check", custom_tcp.to_str().unwrap()], &root)
            .status
            .success(),
        "X18 user-defined Tcp interface must not trigger X0480"
    );

    // 4. X14: std.io scatter/gather/copy_from & std.time monotonic deadline via `x test`
    let pkg = dir.join("x14_pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack x14_streams @0.1.0\n").unwrap();
    fs::write(
        pkg.join("streams_test.x"),
        r#"use std.io
use std.time

fn assert_true(cond: Bool, msg: String) {
    if not cond {
        fail(msg)
    }
}

test "X14 std.io vectored read/write, copy_from, and std.time.deadline boundaries" {
    // Scatter/gather on bounded ring buffer
    const b0 = io.buffer(8) else {
        fail("buffer")
    }
    var buf = b0
    const w = buf.write_vectored(["ab".bytes(), "".bytes(), "cdef".bytes()]) else {
        fail("write_vectored")
    }
    assert_true(cond: w == 6, msg: "wrote 6")

    const parts_opt = buf.read_vectored([2, 0, 3, 4]) else {
        fail("read_vectored")
    }
    const parts = parts_opt else {
        fail("parts none")
    }
    assert_true(cond: parts.len() == 4, msg: "4 parts")
    assert_true(cond: parts[0] == "ab".bytes(), msg: "p0")
    assert_true(cond: parts[1].len() == 0, msg: "p1 zero")
    assert_true(cond: parts[2] == "cde".bytes(), msg: "p2")
    assert_true(cond: parts[3] == "f".bytes(), msg: "p3 tail")

    // Negative length in last slot rejects without consuming prefix
    if buf.write_all("xyz".bytes()).is_err() {
        fail("w2")
    }
    assert_true(cond: buf.read_vectored([2, -1]).is_err(), msg: "neg len rejected")
    const after_neg = buf.read(3) else {
        fail("after neg")
    }
    assert_true(cond: after_neg == some("xyz".bytes()), msg: "prefix not consumed")

    // copy_from from cursor
    const cur = io.cursor("hello world".bytes())
    const next_cur = buf.copy_from(source: cur, limit: 5) else {
        fail("copy_from")
    }
    assert_true(cond: next_cur.position == 5, msg: "copied 5")
    const got = buf.read(5) else {
        fail("read copied")
    }
    assert_true(cond: got == some("hello".bytes()), msg: "hello")

    // std.time.deadline boundaries: zero, positive, remaining
    const d0 = time.deadline(start: 100ms, delay: 0ms) else {
        fail("zero delay")
    }
    assert_true(cond: d0.remaining(100ms) == some(0ms), msg: "zero delay rem")
    const d1 = time.deadline(start: 100ms, delay: 50ms) else {
        fail("50ms delay")
    }
    assert_true(cond: d1.tick_ns > d0.tick_ns, msg: "positive delay")
    assert_true(cond: d1.remaining(120ms) == some(30ms), msg: "remaining 30ms")
    assert_true(cond: d1.remaining(200ms) == some(0ms), msg: "expired rem 0")
}
"#,
    )
    .unwrap();

    let tout = run_x(&["test", pkg.to_str().unwrap()], &root);
    assert!(
        tout.status.success(),
        "X14 x test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&tout.stdout),
        String::from_utf8_lossy(&tout.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}
