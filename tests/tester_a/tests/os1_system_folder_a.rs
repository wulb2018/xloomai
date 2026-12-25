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

fn run_xhost(args: &[&str], cwd: &Path) -> std::process::Output {
    Command::new(bin_path("xhost"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to execute xhost")
}

/// Covers OS1-system-folder-claude.md SF1-SF4:
/// - SF1: fs.Folder@1 vs system.Folder@1 non-interchangeable, list/about use fs.Entry
/// - SF2: x check / x lower / x build --json with dual keys and optionality
/// - SF3: SystemErr propagation with ?, not assignable to FsErr, fire/compensate enforced
/// - SF4: x run permission prompts & explicit --allow-read
#[test]
fn os1_system_folder_sf1_to_sf4_language_and_cli() {
    let root = workspace_root();
    let dir = temp_dir("os1_sf1_sf4");

    // SF1 & SF2: dual-key strand with optional key + build --json
    let dual = dir.join("dual.x");
    fs::write(
        &dual,
        r#"use std.fs
use std.system

/// Dual folder test strand.
strand Dual @1 {
    need legacy_dir: fs.Folder@1
    need struct_dir: system.Folder@1
    need opt_dir: system.Folder@1 optional

    /// Read both folder places and list entries.
    tool check_places() -> Result[String, system.SystemErr] {
        const a = legacy_dir.place()
        const b = struct_dir.place()
        const entries = struct_dir.list("")?
        return ok("\{a}|\{b}|\{entries.len()}")
    }
}
"#,
    )
    .unwrap();

    let chk = run_x(&["check", dual.to_str().unwrap()], &root);
    assert!(
        chk.status.success(),
        "SF2 dual check failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&chk.stdout),
        String::from_utf8_lossy(&chk.stderr)
    );

    let lower = run_x(&["lower", dual.to_str().unwrap()], &root);
    assert!(
        lower.status.success(),
        "SF2 dual lower failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&lower.stdout),
        String::from_utf8_lossy(&lower.stderr)
    );

    let out_dir = dir.join("out");
    let build = run_x(
        &[
            "build",
            "--json",
            "--out",
            out_dir.to_str().unwrap(),
            dual.to_str().unwrap(),
        ],
        &root,
    );
    assert!(
        build.status.success(),
        "SF2 build --json failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let build_json: serde_json::Value =
        serde_json::from_slice(&build.stdout).expect("valid build --json");
    let json_text = build_json.to_string();
    assert!(json_text.contains("legacy_dir"), "missing legacy_dir: {json_text}");
    assert!(json_text.contains("struct_dir"), "missing struct_dir: {json_text}");
    assert!(json_text.contains("opt_dir"), "missing opt_dir: {json_text}");
    assert!(json_text.contains("folder"), "missing folder kind: {json_text}");

    // SF1 & SF3 negative: SystemErr cannot be returned as FsErr
    let err_mix = dir.join("err_mix.x");
    fs::write(
        &err_mix,
        r#"use std.fs
use std.system

/// Bad error mix.
strand BadErr @1 {
    need files: system.Folder@1

    /// Read text with wrong error type.
    /// p: relative path
    tool text(p: String) -> Result[String, fs.FsErr] {
        return files.read_text(p)
    }
}
"#,
    )
    .unwrap();
    let bad_err = run_x(&["check", err_mix.to_str().unwrap()], &root);
    assert!(
        !bad_err.status.success(),
        "SF3 should reject SystemErr returned as FsErr"
    );

    // SF3 negative: write without fire/compensate
    let no_fire = dir.join("no_fire.x");
    fs::write(
        &no_fire,
        r#"use std.system

/// Missing fire effect.
strand NoFire @1 {
    need files: system.Folder@1

    /// Write without fire.
    /// p: relative path
    tool save(p: String) -> Result[Unit, system.SystemErr] {
        return files.write(path: p, data: "hi".bytes())
    }
}
"#,
    )
    .unwrap();
    let nf = run_x(&["check", no_fire.to_str().unwrap()], &root);
    assert!(
        !nf.status.success(),
        "SF3 should reject system.Folder.write without fire"
    );

    // SF4: x run spec/examples/folder_errors.x without permission prompts key `files`
    let example = root.join("spec").join("examples").join("folder_errors.x");
    let denied_run = run_x(&["run", example.to_str().unwrap(), "text", "path=a.txt"], &root);
    assert!(
        !denied_run.status.success(),
        "SF4 unpermitted x run should fail"
    );
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&denied_run.stdout),
        String::from_utf8_lossy(&denied_run.stderr)
    );
    assert!(
        combined.contains("--allow-read") && combined.contains("files="),
        "SF4 should prompt --allow-read files=..., got: {combined}"
    );

    // SF4: with --allow-read it succeeds
    let data_dir = dir.join("data");
    fs::create_dir_all(&data_dir).unwrap();
    fs::write(data_dir.join("a.txt"), "hello-sf4").unwrap();
    let allow_arg = format!("folder_errors.Reader.files={}", data_dir.display());
    let ok_run = run_x(
        &[
            "run",
            "--allow-read",
            &allow_arg,
            "--json",
            example.to_str().unwrap(),
            "text",
            "path=a.txt",
        ],
        &root,
    );
    assert!(
        ok_run.status.success(),
        "SF4 permitted x run failed: {}",
        String::from_utf8_lossy(&ok_run.stderr)
    );
    let out_str = String::from_utf8_lossy(&ok_run.stdout);
    assert!(out_str.contains("hello-sf4"), "SF4 unexpected output: {out_str}");

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS1-system-folder-claude.md SF8-SF10:
/// - Offline FakeFolder + FakeSystemFolder via `x test`
#[test]
fn os1_system_folder_sf8_to_sf10_offline_fakes() {
    let root = workspace_root();
    let dir = temp_dir("os1_sf8_sf10");
    fs::write(dir.join("x.pack"), "pack sf_offline @0.1.0\n").unwrap();
    fs::write(
        dir.join("app.x"),
        r#"use std.system

/// Worker using system.Folder.
strand Worker @1 {
    need files: system.Folder@1

    /// Return folder place.
    tool place() -> String {
        return files.place()
    }

    /// Return whether folder is writable.
    tool writable() -> Bool {
        return files.can_write()
    }

    /// Exercise all nine folder operations.
    tool run_all() -> Result[String, system.SystemErr] uses fire {
        const m = fire files.make_folder("sub") compensate none
        m?
        const w = fire files.write(path: "sub/a.txt", data: "hi".bytes()) compensate none
        w?
        const a = fire files.append(path: "sub/a.txt", data: "!".bytes()) compensate none
        a?
        const txt = files.read_text("sub/a.txt")?
        const part = files.read(path: "sub/a.txt", start: 1, len: 2)?
        const info = files.about("sub/a.txt")?
        const items = files.list("sub")?
        const rn = fire files.rename(path: "sub/a.txt", to: "sub/b.txt") compensate none
        rn?
        const rm = fire files.remove("sub/b.txt") compensate none
        rm?
        return ok("\{txt}|\{part.len()}|\{info.size}|\{items.len()}")
    }

    /// Read text file.
    /// p: relative path
    tool read_only_text(p: String) -> Result[String, system.SystemErr] {
        return files.read_text(p)
    }

    /// Append text to file.
    /// p: relative path
    /// s: text to append
    tool append_one(p: String, s: String) -> Result[Unit, system.SystemErr] uses fire {
        const r = fire files.append(path: p, data: s.bytes()) compensate none
        return r
    }
}

/// Dual-alias worker sharing one FakeFolder storage.
strand DualAlias @1 {
    need f1: system.Folder@1
    need f2: system.Folder@1

    /// Read from alias 1.
    /// p: relative path
    tool read1(p: String) -> Result[String, system.SystemErr] {
        return f1.read_text(p)
    }

    /// Read from alias 2.
    /// p: relative path
    tool read2(p: String) -> Result[String, system.SystemErr] {
        return f2.read_text(p)
    }

    /// Append through alias 2.
    /// p: relative path
    /// s: text to append
    tool append2(p: String, s: String) -> Result[Unit, system.SystemErr] uses fire {
        const r = fire f2.append(path: p, data: s.bytes()) compensate none
        return r
    }
}
"#,
    )
    .unwrap();

    fs::write(
        dir.join("app_test.x"),
        r#"use std.fs
use std.system
use std.testing

fn assert_true(cond: Bool, msg: String) {
    if not cond {
        fail(msg)
    }
}

test "SF8 nine operations and legacy error mapping" {
    weave testing.FakeFolder as storage
    weave testing.FakeSystemFolder as files
    const w = weave Worker

    const run_res = fire w.run_all() compensate none
    const summary = run_res else {
        fail("run_all failed")
    }
    assert_true(cond: summary == "hi!|2|3|1", msg: "summary mismatch: \{summary}")

    const missing = w.read_only_text("nope.txt")
    match missing {
        ok(_) => fail("expected missing err")
        err(e) => {
            assert_true(cond: e.operation == "fs.read_text", msg: "op")
            assert_true(cond: e.origin == system.Origin.unknown, msg: "origin")
            assert_true(cond: e.kind == system.ErrorKind.not_found, msg: "kind")
            assert_true(cond: e.raw == system.RawCode.not_recorded, msg: "raw")
            assert_true(cond: e.outcome_known == false, msg: "outcome_known")
        }
    }
}

test "SF9 planned fail_next override, place/can_write skip, high-bit raw code" {
    const storage = weave testing.FakeFolder as storage
    const files = weave testing.FakeSystemFolder as files
    const w = weave Worker

    storage.put(path: "log.txt", body: "A")
    files.fail_next(system.SystemErr {
        operation: "fs.first",
        origin: system.Origin.policy,
        kind: system.ErrorKind.permission_denied,
        raw: system.RawCode.absent,
        progress: system.Progress.not_applicable,
        outcome_known: true,
        retry: system.Retry.no,
    })
    files.fail_next(system.SystemErr {
        operation: "fs.append",
        origin: system.Origin.os,
        kind: system.ErrorKind.busy,
        raw: system.RawCode.present(domain: "ntstatus", code: 3221225506),
        progress: system.Progress.bytes(requested: some(4), completed: none),
        outcome_known: false,
        retry: system.Retry.when_ready,
    })

    // place and can_write must NOT consume fail_next
    assert_true(cond: w.place().len() > 0, msg: "place")
    assert_true(cond: w.writable() == true, msg: "writable")

    // append gets the second planned error and does not modify log.txt
    const ap1 = fire w.append_one(p: "log.txt", s: "B") compensate none
    match ap1 {
        ok(_) => fail("expected planned failure")
        err(e) => {
            assert_true(cond: e.operation == "fs.append", msg: "op")
            assert_true(cond: e.origin == system.Origin.os, msg: "origin")
            assert_true(cond: e.kind == system.ErrorKind.busy, msg: "kind")
            assert_true(cond: e.raw == system.RawCode.present(domain: "ntstatus", code: 3221225506), msg: "raw")
            assert_true(cond: e.progress == system.Progress.bytes(requested: some(4), completed: none), msg: "progress")
            assert_true(cond: e.outcome_known == false, msg: "outcome")
            assert_true(cond: e.retry == system.Retry.when_ready, msg: "retry")
        }
    }
    const unchanged = w.read_only_text("log.txt") else {
        fail("read log.txt")
    }
    assert_true(cond: unchanged == "A", msg: "unchanged")

    // Underlying storage.fail_next still works, then normal append writes once
    storage.fail_next(fs.FsErr.busy("log.txt"))
    const ap2 = fire w.append_one(p: "log.txt", s: "B") compensate none
    match ap2 {
        ok(_) => fail("expected storage failure")
        err(e) => {
            assert_true(cond: e.kind == system.ErrorKind.busy, msg: "storage kind")
            assert_true(cond: e.origin == system.Origin.unknown, msg: "storage origin")
        }
    }
    const app_c = fire w.append_one(p: "log.txt", s: "C") compensate none
    assert_true(cond: app_c.is_ok(), msg: "append C failed")
    const after_txt = w.read_only_text("log.txt") else {
        fail("read after append")
    }
    assert_true(cond: after_txt == "AC", msg: "after append")
}

test "SF10 two aliases share storage with isolated fail_next" {
    const storage = weave testing.FakeFolder as storage
    const f1 = weave testing.FakeSystemFolder as f1
    weave testing.FakeSystemFolder as f2
    const w = weave DualAlias

    storage.put(path: "shared.txt", body: "v1")
    f1.fail_next(system.SystemErr {
        operation: "fs.read_text",
        origin: system.Origin.policy,
        kind: system.ErrorKind.permission_denied,
        raw: system.RawCode.absent,
        progress: system.Progress.not_applicable,
        outcome_known: true,
        retry: system.Retry.no,
    })

    const r2 = w.read2("shared.txt") else {
        fail("f2 read failed")
    }
    assert_true(cond: r2 == "v1", msg: "f2 read")
    assert_true(cond: w.read1("shared.txt").is_err(), msg: "f1 err")
    const app_u = fire w.append2(p: "shared.txt", s: "+v2") compensate none
    assert_true(cond: app_u.is_ok(), msg: "append2 failed")
    const r1 = w.read1("shared.txt") else {
        fail("f1 read after update failed")
    }
    assert_true(cond: r1 == "v1+v2", msg: "shared update")
}
"#,
    )
    .unwrap();

    let out = run_x(&["test", dir.to_str().unwrap()], &root);
    assert!(
        out.status.success(),
        "SF8-SF10 x test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS1-system-folder-claude.md SF5-SF7 & OS1-system-folder-codex.md SFR1-SFR7:
/// Real host execution with dual keys, read-only/hidden/bad_path/missing/invalid_utf8/append,
/// and hot-swap (--replace) between fs.Folder@1 and system.Folder@1.
#[test]
fn os1_system_folder_sf5_to_sf7_and_sfr_host_runtime() {
    let root = workspace_root();
    let dir = temp_dir("os1_sf_host");
    let ro_dir = dir.join("ro_data");
    let rw_dir = dir.join("rw_data");
    fs::create_dir_all(&ro_dir).unwrap();
    fs::create_dir_all(&rw_dir).unwrap();
    fs::write(ro_dir.join("hello.txt"), "abcdef").unwrap();
    fs::write(ro_dir.join("bad_utf8.bin"), [0x61u8, 0xFF, 0xFE]).unwrap();
    fs::write(ro_dir.join(".hidden"), "secret").unwrap();
    fs::write(rw_dir.join("existing.txt"), "one").unwrap();

    let src = dir.join("host_probe.x");
    fs::write(
        &src,
        r#"use std.fs
use std.json
use std.system

/// Host probe for system.Folder and fs.Folder.
strand Probe @1 {
    need ro: system.Folder@1
    need rw: system.Folder@1
    need old_ro: fs.Folder@1

    /// Check reads and structured error fields.
    tool check_read_and_errors() -> String {
        const short = ro.read(path: "hello.txt", start: 4, len: 10) else {
            fail("short read failed")
        }
        const eof_read = ro.read(path: "hello.txt", start: 6, len: 4) else {
            fail("eof read failed")
        }
        const old_txt = old_ro.read_text("hello.txt") else {
            fail("old read failed")
        }

        const e_missing = ro.read_text("does_not_exist_999.txt")
        const e_hidden = ro.read_text(".hidden")
        const e_bad = ro.read_text("../outside.txt")
        const e_utf8 = ro.read_text("bad_utf8.bin")

        const j_missing = match e_missing {
            ok(_) => "unexpected_ok"
            err(e) => json.encode(e)
        }
        const j_hidden = match e_hidden {
            ok(_) => "unexpected_ok"
            err(e) => json.encode(e)
        }
        const j_bad = match e_bad {
            ok(_) => "unexpected_ok"
            err(e) => json.encode(e)
        }
        const j_utf8 = match e_utf8 {
            ok(_) => "unexpected_ok"
            err(e) => json.encode(e)
        }
        return "\{short.len()}|\{eof_read.len()}|\{old_txt}|||\{j_missing}|||\{j_hidden}|||\{j_bad}|||\{j_utf8}"
    }

    /// Check write rejections, append once, and rename conflict.
    tool check_writes() -> String uses fire {
        const e_ro_write = fire ro.write(path: "x.txt", data: "123".bytes()) compensate none
        const e_ro_remove = fire ro.remove("hello.txt") compensate none
        const a1 = fire rw.append(path: "log.txt", data: "line1\n".bytes()) compensate none
        if a1.is_err() {
            fail("append failed")
        }
        const after_append = rw.read_text("log.txt") else {
            fail("read_text after append failed")
        }
        const w1 = fire rw.write(path: "other.txt", data: "two".bytes()) compensate none
        if w1.is_err() {
            fail("write other failed")
        }
        const e_rename = fire rw.rename(path: "other.txt", to: "existing.txt") compensate none

        const j_ro_w = match e_ro_write {
            ok(_) => "unexpected_ok"
            err(e) => json.encode(e)
        }
        const j_ro_r = match e_ro_remove {
            ok(_) => "unexpected_ok"
            err(e) => json.encode(e)
        }
        const j_ren = match e_rename {
            ok(_) => "unexpected_ok"
            err(e) => json.encode(e)
        }
        return "\{after_append}|||\{j_ro_w}|||\{j_ro_r}|||\{j_ren}"
    }

    /// Negative start should fault the strand.
    tool neg_read() -> Result[Bytes, system.SystemErr] {
        return ro.read(path: "hello.txt", start: -1, len: 2)
    }
}
"#,
    )
    .unwrap();

    let out_dir = dir.join("build");
    let b = run_x(
        &["build", "--out", out_dir.to_str().unwrap(), src.to_str().unwrap()],
        &root,
    );
    assert!(
        b.status.success(),
        "build probe failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );
    let xs = out_dir.join("host_probe.Probe.xs");
    assert!(xs.exists(), "missing built xs at {}", xs.display());

    let allow_ro = format!("host_probe.Probe.ro={}", ro_dir.display());
    let allow_old = format!("host_probe.Probe.old_ro={}", ro_dir.display());
    let allow_rw = format!("host_probe.Probe.rw={}", rw_dir.display());

    let res = run_xhost(
        &[
            "--allow-read",
            &allow_ro,
            "--allow-read",
            &allow_old,
            "--allow-write",
            &allow_rw,
            xs.to_str().unwrap(),
            "--call-json",
            "1.check_read_and_errors={}",
        ],
        &root,
    );
    assert!(
        res.status.success(),
        "xhost check_read_and_errors failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
    let raw_out = String::from_utf8_lossy(&res.stdout);
    let rhs = raw_out.trim().split_once(" = ").map(|(_, v)| v).unwrap_or(raw_out.trim());
    let decoded: String = serde_json::from_str(rhs).unwrap_or_else(|_| rhs.to_string());
    let parts: Vec<&str> = decoded.split("|||").collect();
    assert_eq!(parts.len(), 5, "unexpected parts: {decoded}");
    assert!(parts[0].contains("2|0|abcdef"), "short/eof/old read: {}", parts[0]);

    // Missing: os + not_found + present raw code, no path leaked
    assert!(parts[1].contains("\"os\"") && parts[1].contains("\"not_found\""), "missing: {}", parts[1]);
    assert!(parts[1].contains("\"present\""), "missing should have present raw code: {}", parts[1]);
    assert!(!parts[1].contains("does_not_exist_999") && !parts[1].contains("ro_data"), "path leaked: {}", parts[1]);

    // Hidden: policy + permission_denied + absent
    assert!(parts[2].contains("\"policy\"") && parts[2].contains("\"permission_denied\""), "hidden: {}", parts[2]);
    assert!(parts[2].contains("\"absent\""), "hidden should have absent raw: {}", parts[2]);
    assert!(!parts[2].contains(".hidden"), "hidden name leaked: {}", parts[2]);

    // Bad path: bad_path + absent
    assert!(parts[3].contains("\"bad_path\"") && parts[3].contains("\"absent\""), "bad_path: {}", parts[3]);
    assert!(!parts[3].contains("outside.txt"), "bad path leaked: {}", parts[3]);

    // Invalid UTF-8: invalid_utf8
    assert!(parts[4].contains("\"invalid_utf8\""), "utf8: {}", parts[4]);
    assert!(!parts[4].contains("bad_utf8.bin"), "utf8 path leaked: {}", parts[4]);

    // Check writes (read-only write/remove, append once, rename conflict)
    let wres = run_xhost(
        &[
            "--allow-read",
            &allow_ro,
            "--allow-read",
            &allow_old,
            "--allow-write",
            &allow_rw,
            xs.to_str().unwrap(),
            "--call-json",
            "1.check_writes={}",
        ],
        &root,
    );
    assert!(
        wres.status.success(),
        "xhost check_writes failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&wres.stdout),
        String::from_utf8_lossy(&wres.stderr)
    );
    let raw_wout = String::from_utf8_lossy(&wres.stdout);
    let wrhs = raw_wout.trim().split_once(" = ").map(|(_, v)| v).unwrap_or(raw_wout.trim());
    let wdecoded: String = serde_json::from_str(wrhs).unwrap_or_else(|_| wrhs.to_string());
    let wparts: Vec<&str> = wdecoded.split("|||").collect();
    assert_eq!(wparts.len(), 4, "unexpected write parts: {wdecoded}");
    assert!(wparts[0].contains("line1"), "append content: {}", wparts[0]);
    assert_eq!(
        fs::read_to_string(rw_dir.join("log.txt")).unwrap(),
        "line1\n",
        "append must write exactly once"
    );
    assert!(
        wparts[1].contains("\"policy\"") && wparts[1].contains("\"permission_denied\"") && wparts[1].contains("\"outcome_known\":true"),
        "ro write: {}",
        wparts[1]
    );
    assert!(
        wparts[2].contains("\"policy\"") && wparts[2].contains("\"permission_denied\""),
        "ro remove: {}",
        wparts[2]
    );
    assert!(
        wparts[3].contains("\"already_exists\"") && wparts[3].contains("\"not_applicable\""),
        "rename conflict: {}",
        wparts[3]
    );

    // Negative start faults the strand
    let neg = run_xhost(
        &[
            "--allow-read",
            &allow_ro,
            "--allow-read",
            &allow_old,
            "--allow-write",
            &allow_rw,
            xs.to_str().unwrap(),
            "--call-json",
            "1.neg_read={}",
        ],
        &root,
    );
    assert!(!neg.status.success(), "SF3/SFR3 negative start must fault");

    // SFR2: Hot-swap (--replace) same key `box` between fs.Folder@1 and system.Folder@1
    let v1_dir = dir.join("swap_src_1");
    let v2_dir = dir.join("swap_src_2");
    fs::create_dir_all(&v1_dir).unwrap();
    fs::create_dir_all(&v2_dir).unwrap();
    let v1 = v1_dir.join("swap_box.x");
    let v2 = v2_dir.join("swap_box.x");
    fs::write(
        &v1,
        r#"use std.fs
/// Legacy box reader.
strand BoxReader @1 {
    need box: fs.Folder@1
    /// Read hello.txt.
    tool read_it() -> String {
        const s = box.read_text("hello.txt") else {
            fail("read failed")
        }
        return s
    }
}
"#,
    )
    .unwrap();
    fs::write(
        &v2,
        r#"use std.system
/// Structured box reader.
strand BoxReader @1 {
    need box: system.Folder@1
    /// Read hello.txt.
    tool read_it() -> String {
        const s = box.read_text("hello.txt") else {
            fail("read failed")
        }
        return s
    }
}
"#,
    )
    .unwrap();
    let swap_out1 = dir.join("swap1");
    let swap_out2 = dir.join("swap2");
    assert!(run_x(&["build", "--out", swap_out1.to_str().unwrap(), v1.to_str().unwrap()], &root).status.success());
    assert!(run_x(&["build", "--out", swap_out2.to_str().unwrap(), v2.to_str().unwrap()], &root).status.success());
    let xs1 = swap_out1.join("swap_box.BoxReader.xs");
    let xs2 = swap_out2.join("swap_box.BoxReader.xs");
    let allow_box = format!("swap_box.BoxReader.box={}", ro_dir.display());
    let swap = run_xhost(
        &[
            "--allow-read",
            &allow_box,
            xs1.to_str().unwrap(),
            "--replace",
            "1",
            xs2.to_str().unwrap(),
            "--call-json",
            "1.read_it={}",
        ],
        &root,
    );
    assert!(
        swap.status.success(),
        "SFR2 hot-swap fs.Folder -> system.Folder failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&swap.stdout),
        String::from_utf8_lossy(&swap.stderr)
    );
    assert!(
        String::from_utf8_lossy(&swap.stdout).contains("abcdef"),
        "SFR2 hot-swap unexpected output: {}",
        String::from_utf8_lossy(&swap.stdout)
    );

    let _ = fs::remove_dir_all(&dir);
}
