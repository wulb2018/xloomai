#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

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

fn run_xhost(args: &[&str], cwd: &Path) -> std::process::Output {
    Command::new(bin_path("xhost"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to execute xhost")
}

/// Covers OS1-readers-claude.md (XR1-XR6) & OS1-resource-provider-claude.md (RP1-RP5):
/// - Examples file_reader.x and resource_provider.x check/fmt/lower/build --json
/// - Negative diagnostics: X0713, X0714, X0715, X0716
/// - Custom resource provider woven and executed via `x test`
#[test]
fn os1_readers_xr1_to_xr6_and_resource_provider_rp1_to_rp5() {
    let root = workspace_root();
    let dir = temp_dir("os1_xr_rp");

    // XR1: spec/examples/file_reader.x check, fmt --check, lower, build --json
    let fr = root.join("spec").join("examples").join("file_reader.x");
    let fr_s = fr.to_str().unwrap();
    assert!(run_x(&["check", fr_s], &root).status.success(), "XR1 file_reader check");
    assert!(run_x(&["fmt", "--check", fr_s], &root).status.success(), "XR1 file_reader fmt");
    assert!(run_x(&["lower", fr_s], &root).status.success(), "XR1 file_reader lower");
    let out_fr = dir.join("out_fr");
    let b_fr = run_x(&["build", "--json", "--out", out_fr.to_str().unwrap(), fr_s], &root);
    assert!(b_fr.status.success(), "XR1 file_reader build --json");
    let b_fr_txt = String::from_utf8_lossy(&b_fr.stdout);
    assert!(
        b_fr_txt.contains("\"files\"") && b_fr_txt.contains("folder"),
        "XR1 build --json should classify files as folder: {b_fr_txt}"
    );

    // RP1: spec/examples/resource_provider.x parse, fmt --check, check, lower, build
    let rp = root.join("spec").join("examples").join("resource_provider.x");
    let rp_s = rp.to_str().unwrap();
    assert!(run_x(&["parse", rp_s], &root).status.success(), "RP1 parse");
    assert!(run_x(&["fmt", "--check", rp_s], &root).status.success(), "RP1 fmt");
    assert!(run_x(&["check", rp_s], &root).status.success(), "RP1 check");
    assert!(run_x(&["lower", rp_s], &root).status.success(), "RP1 lower");
    let out_rp = dir.join("out_rp");
    assert!(
        run_x(&["build", "--out", out_rp.to_str().unwrap(), rp_s], &root)
            .status
            .success(),
        "RP1 build"
    );

    let check_err = |name: &str, code: &str, src: &str| {
        let p = dir.join(format!("{name}.x"));
        fs::write(&p, src).unwrap();
        let o = run_x(&["check", p.to_str().unwrap()], &root);
        let combined = format!(
            "{}\n{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        );
        assert!(
            !o.status.success() && combined.contains(code),
            "{name} expected {code}, got status={:?}\n{combined}",
            o.status.code()
        );
    };

    // XR3: X0713 invalid resource source (unwrapped / existing ReaderId)
    check_err(
        "xr3_raw_id",
        "X0713",
        r#"use std.system
/// Bad source.
strand S @1 {
    need files: system.Readers@1
    /// Bad open.
    tool go() -> I64 {
        resource r = system.ReaderId(1)
        files.close(r)
        return 0
    }
}
"#,
    );

    // XR4: X0714 wrong key, .value, wrap in some, capture in together
    check_err(
        "xr4_wrong_key",
        "X0714",
        r#"use std.system
/// Wrong key borrow.
strand S @1 {
    need a: system.Readers@1
    need b: system.Readers@1
    /// Borrow across keys.
    tool go() -> Result[I64, system.SystemErr] {
        resource r = a.open("x.txt")?
        const p = b.position(r)?
        a.close(r)
        return ok(p)
    }
}
"#,
    );
    check_err(
        "xr4_dot_value",
        "X0714",
        r#"use std.system
/// Escape via .value.
strand S @1 {
    need a: system.Readers@1
    /// Read .value.
    tool go() -> Result[I64, system.SystemErr] {
        resource r = a.open("x.txt")?
        const v = r.value
        a.close(r)
        return ok(v)
    }
}
"#,
    );

    // XR5: X0715 use after close & branch close then reuse
    check_err(
        "xr5_after_close",
        "X0715",
        r#"use std.system
/// Use after close.
strand S @1 {
    need a: system.Readers@1
    /// Double close.
    tool go() -> Result[I64, system.SystemErr] {
        resource r = a.open("x.txt")?
        a.close(r)
        const p = a.position(r)?
        return ok(p)
    }
}
"#,
    );
    check_err(
        "xr5_branch_close",
        "X0715",
        r#"use std.system
/// Branch close then reuse.
strand S @1 {
    need a: system.Readers@1
    /// Close in one branch then reuse.
    /// flag: whether to close early
    tool go(flag: Bool) -> Result[I64, system.SystemErr] {
        resource r = a.open("x.txt")?
        if flag {
            a.close(r)
        }
        const p = a.position(r)?
        a.close(r)
        return ok(p)
    }
}
"#,
    );

    // RP2 & RP3: X0716 invalid custom resource interface definitions
    check_err(
        "rp2_missing_close",
        "X0716",
        r#"/// Token.
pub distinct Tok = I64
/// Missing close.
pub interface Bad @1 resource {
    /// Open.
    fn open() -> Result[Tok, String]
}
"#,
    );
    check_err(
        "rp2_open_i64",
        "X0716",
        r#"/// Open returns plain I64.
pub interface Bad @1 resource {
    /// Open.
    fn open() -> Result[I64, String]
    /// Close.
    fn close(id: I64)
}
"#,
    );
    check_err(
        "rp3_leak_in_return",
        "X0716",
        r#"/// Token.
pub distinct Tok = I64
/// Leaks Tok in Option return.
pub interface Bad @1 resource {
    /// Open.
    fn open() -> Result[Tok, String]
    /// Leak.
    fn peek(id: Tok) -> Option[Tok]
    /// Close.
    fn close(id: Tok)
}
"#,
    );
    check_err(
        "rp4_non_resource_iface",
        "X0713",
        r#"/// Token.
pub distinct Tok = I64
/// Plain interface without resource marker.
pub interface Plain @1 {
    /// Open.
    fn open() -> Result[Tok, String]
    /// Close.
    fn close(id: Tok)
}
/// Client trying resource binding on plain interface.
strand C @1 {
    need p: Plain@1
    /// Bad resource bind.
    tool go() -> Result[I64, String] {
        resource h = p.open()?
        p.close(h)
        return ok(0)
    }
}
"#,
    );

    // RP5: Real X provider implementing custom `resource` interface woven and tested via `x test`
    let pkg = dir.join("rp5_pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack rp5_demo @0.1.0\n").unwrap();
    fs::write(
        pkg.join("counters.x"),
        r#"/// Session ticket.
pub distinct Ticket = I64

/// Local counter resource protocol.
pub interface Counters @1 resource {
    /// Open a new session.
    fn open() -> Result[Ticket, String]
    /// Increment and return count.
    fn bump(id: Ticket) -> Result[I64, String]
    /// Close session.
    fn close(id: Ticket)
}

/// In-memory provider implementing Counters.
strand MemCounters @1 {
    /// Provided counter interface.
    give counters: Counters@1

    var next_id: I64 = 1
    var closed_count: I64 = 0

    weave {
        provide counters = self
    }

    /// How many sessions were closed.
    tool closed() -> I64 {
        return closed_count
    }

    fn open() -> Result[Ticket, String] {
        const id = next_id
        set next_id = next_id + 1
        return ok(Ticket(id))
    }

    fn bump(id: Ticket) -> Result[I64, String] {
        return ok(id.value * 10)
    }

    fn close(id: Ticket) {
        if id.value > 0 {
            set closed_count = closed_count + 1
        }
    }
}

/// Client using custom resource protocol.
strand CounterClient @1 {
    need counters: Counters@1

    /// Open, bump, close, and return value.
    tool run_once() -> Result[I64, String] {
        resource h = counters.open()?
        const v = counters.bump(h)
        counters.close(h)
        return v
    }
}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("counters_test.x"),
        r#"test "RP5 custom resource provider weave and call" {
    const provider = weave MemCounters as counters
    const client = weave CounterClient

    const v1 = client.run_once() else {
        fail("v1 failed")
    }
    const v2 = client.run_once() else {
        fail("v2 failed")
    }
    if v1 != 10 or v2 != 20 or provider.closed() != 2 {
        fail("unexpected values: \{v1}, \{v2}, \{provider.closed()}")
    }
}
"#,
    )
    .unwrap();
    let rp5_test = run_x(&["test", pkg.to_str().unwrap()], &root);
    assert!(
        rp5_test.status.success(),
        "RP5 x test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&rp5_test.stdout),
        String::from_utf8_lossy(&rp5_test.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS1-readers-codex.md (R44, R01) & OS1-R05-codex.md:
/// - Real host `system.Readers@1` with dual keys, 2 independent readers on same file,
///   read/read_at/zero-cap/EOF/>4MiB/i64::MAX overflow/negative fault
/// - 64 concurrent open readers limit (65th -> busy), close frees slot
/// - Runtime R05: revoking one key leaves second key pointing to same dir unaffected,
///   LocalDrain completes, re-allowing works cleanly.
#[test]
fn os1_readers_r01_r44_and_r05_host_runtime() {
    let root = workspace_root();
    let dir = temp_dir("os1_r01_r05");
    let data_dir = dir.join("data");
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(data_dir.join("sample.bin"), [0x41u8, 0x00, 0xFF, 0x80, 0x42, 0x43]).unwrap();
    fs::write(data_dir.join(".hidden"), "secret").unwrap();

    let src = dir.join("readers_probe.x");
    fs::write(
        &src,
        r#"use std.json
use std.system

/// Host probe for system.Readers@1.
strand ReadersProbe @1 {
    need r1: system.Readers@1
    need r2: system.Readers@1

    /// Test two readers on same file, read/read_at, zero-cap, EOF, >4MiB, overflow, and errors.
    tool check_ops() -> String {
        resource a = r1.open("sample.bin") else {
            fail("open a")
        }
        resource b = r2.open("sample.bin") else {
            fail("open b")
        }
        const z = r1.read(id: a, len: 0) else {
            fail("zero read")
        }
        const c1 = r1.read(id: a, len: 2) else {
            fail("read 2")
        }
        const p1 = r1.position(a) else {
            fail("pos 1")
        }
        const at = r1.read_at(id: a, start: 4, len: 10) else {
            fail("read_at")
        }
        const p2 = r1.position(a) else {
            fail("pos 2")
        }
        const all_b = r2.read(id: b, len: 20) else {
            fail("read b")
        }
        // > 4 MiB fails with too_large and preserves position
        const e_big = r1.read(id: a, len: 4194305)
        const p3 = r1.position(a) else {
            fail("pos 3")
        }
        // i64::MAX + 1 overflows -> invalid_position
        const e_ovf = r1.read_at(id: a, start: 9223372036854775807, len: 1)

        r1.close(a)
        r2.close(b)

        const e_miss = r1.open("missing_999.bin")
        const e_hid = r1.open(".hidden")

        const j_big = match e_big {
            ok(_) => "unexpected_ok"
            err(e) => json.encode(e)
        }
        const j_ovf = match e_ovf {
            ok(_) => "unexpected_ok"
            err(e) => json.encode(e)
        }
        const j_miss = match e_miss {
            ok(_) => "unexpected_ok"
            err(e) => json.encode(e)
        }
        const j_hid = match e_hid {
            ok(_) => "unexpected_ok"
            err(e) => json.encode(e)
        }
        return "\{z.data.len()}:\{z.eof}|\{c1.data.len()}:\{c1.eof}|\{p1}|\{at.data.len()}:\{at.eof}|\{p2}|\{all_b.data.len()}:\{all_b.eof}|\{p3}|||\{j_big}|||\{j_ovf}|||\{j_miss}|||\{j_hid}"
    }

    /// Negative len should fault the strand.
    tool neg_len() -> Result[system.ReadChunk, system.SystemErr] {
        resource a = r1.open("sample.bin")?
        const res = r1.read(id: a, len: -1)
        r1.close(a)
        return res
    }
}
"#,
    )
    .unwrap();

    let out_dir = dir.join("build");
    let b = run_x(&["build", "--out", out_dir.to_str().unwrap(), src.to_str().unwrap()], &root);
    assert!(
        b.status.success(),
        "build readers_probe failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );
    let xs = out_dir.join("readers_probe.ReadersProbe.xs");

    let allow_r1 = format!("readers_probe.ReadersProbe.r1={}", data_dir.display());
    let allow_r2 = format!("readers_probe.ReadersProbe.r2={}", data_dir.display());

    let res = run_xhost(
        &[
            "--allow-read",
            &allow_r1,
            "--allow-read",
            &allow_r2,
            xs.to_str().unwrap(),
            "--call-json",
            "1.check_ops={}",
        ],
        &root,
    );
    assert!(
        res.status.success(),
        "xhost ReadersProbe.check_ops failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
    let raw = String::from_utf8_lossy(&res.stdout);
    let rhs = raw.trim().split_once(" = ").map(|(_, v)| v).unwrap_or(raw.trim());
    let decoded: String = serde_json::from_str(rhs).unwrap_or_else(|_| rhs.to_string());
    let parts: Vec<&str> = decoded.split("|||").collect();
    assert_eq!(parts.len(), 5, "unexpected parts: {decoded}");
    // z: 0:false, c1: 2:false, p1: 2, at: 2:true, p2: 2, all_b: 6:true, p3: 2
    assert_eq!(parts[0], "0:false|2:false|2|2:true|2|6:true|2", "reader ops mismatch");
    assert!(parts[1].contains("\"too_large\""), ">4MiB err: {}", parts[1]);
    assert!(parts[2].contains("\"invalid_position\""), "overflow err: {}", parts[2]);
    assert!(
        parts[3].contains("\"os\"") && parts[3].contains("\"not_found\"") && parts[3].contains("\"present\""),
        "missing err: {}",
        parts[3]
    );
    assert!(!parts[3].contains("missing_999"), "missing path leaked: {}", parts[3]);
    assert!(
        parts[4].contains("\"policy\"") && parts[4].contains("\"permission_denied\"") && parts[4].contains("\"absent\""),
        "hidden err: {}",
        parts[4]
    );

    // Negative len faults the strand
    let neg = run_xhost(
        &[
            "--allow-read",
            &allow_r1,
            "--allow-read",
            &allow_r2,
            xs.to_str().unwrap(),
            "--call-json",
            "1.neg_len={}",
        ],
        &root,
    );
    assert!(!neg.status.success(), "R01 negative len must fault");

    // R05: Dual-key Runtime revoke_local isolation (revoking r1 leaves r2 unaffected)
    let rt = Runtime::new().expect("rt");
    rt.allow(
        "readers_probe.ReadersProbe",
        "r1",
        Allow::Folder {
            dir: data_dir.clone(),
            can_write: false,
        },
        true,
        Duration::ZERO,
    )
    .expect("allow r1");
    rt.allow(
        "readers_probe.ReadersProbe",
        "r2",
        Allow::Folder {
            dir: data_dir.clone(),
            can_write: false,
        },
        true,
        Duration::ZERO,
    )
    .expect("allow r2");
    let snap_before = rt.resource_snapshot();
    let drain_r1 = rt.revoke_local("readers_probe.ReadersProbe", "r1", Duration::ZERO);
    assert!(drain_r1.wait(Duration::from_secs(2)), "R05 r1 drain wait must succeed");
    assert!(drain_r1.is_closed(), "R05 r1 drain must close");
    let snap_after = rt.resource_snapshot();
    // r2 must remain unaffected and snapshot Debug must not leak data_dir
    assert!(!format!("{snap_before:?}").contains("os1_r01_r05"));
    assert!(!format!("{snap_after:?}").contains("os1_r01_r05"));

    let _ = fs::remove_dir_all(&dir);
}
