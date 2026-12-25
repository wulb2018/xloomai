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

/// Build a tiny native helper executable in `dir` for cross-platform process tests.
fn build_helper_exe(dir: &Path) -> PathBuf {
    let rs = dir.join("helper.rs");
    let exe = dir.join(format!("helper{}", std::env::consts::EXE_SUFFIX));
    fs::write(
        &rs,
        r#"use std::env;
use std::fs::OpenOptions;
use std::io::Write;
use std::process;
use std::thread;
use std::time::Duration;

fn main() {
    let args: Vec<String> = env::args().skip(1).collect();
    let mut i = 0;
    if let Some(a) = args.get(0) {
        if let Some(path) = a.strip_prefix("--count=") {
            if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
                let _ = f.write_all(b"1\n");
            }
            i = 1;
        }
    }
    let cmd = args.get(i).map(|s| s.as_str()).unwrap_or("ok");
    match cmd {
        "ok" => {
            let _ = std::io::stdout().write_all(&[0x41, 0x00, 0xFF, 0x42]);
            let _ = std::io::stderr().write_all(&[0x45, 0x00, 0xFE]);
            process::exit(0);
        }
        "exit23" => process::exit(23),
        "exit143" => process::exit(143),
        "high_code" => {
            process::exit(0xC000_0005u32 as i32);
        }
        "sig15" => {
            #[cfg(unix)]
            {
                extern "C" {
                    fn getpid() -> i32;
                    fn kill(pid: i32, sig: i32) -> i32;
                }
                unsafe {
                    kill(getpid(), 15);
                }
                thread::sleep(Duration::from_secs(5));
            }
            process::exit(143);
        }
        "sleep" => {
            thread::sleep(Duration::from_secs(5));
        }
        "pwd" => {
            let cwd = env::current_dir().unwrap();
            let _ = std::io::stdout().write_all(cwd.to_string_lossy().as_bytes());
        }
        "big_out" => {
            let chunk = vec![b'X'; 1024 * 1024];
            let mut out = std::io::stdout().lock();
            for _ in 0..17 {
                if out.write_all(&chunk).is_err() {
                    break;
                }
            }
        }
        _ => process::exit(0),
    }
}
"#,
    )
    .unwrap();

    let status = Command::new("rustc")
        .args(["-O", rs.to_str().unwrap(), "-o", exe.to_str().unwrap()])
        .status()
        .expect("failed to invoke rustc for helper");
    assert!(status.success(), "rustc failed to compile helper");
    exe
}

/// Covers OS1-system-program-claude.md SP1-SP5:
/// - SP1-SP2: system.Program@1 vs process.Program@1, build --json, x run prompt
/// - SP3-SP5: FakeSystemProgram isolation, exit/signal/cut, ProcessFailure phases & states
#[test]
fn os1_system_program_sp1_to_sp5_language_and_offline_fakes() {
    let root = workspace_root();
    let dir = temp_dir("os1_sp1_sp5");

    // SP2: dual-key build --json
    let dual = dir.join("dual_prog.x");
    fs::write(
        &dual,
        r#"use std.process
use std.system

/// Dual program test strand.
strand DualProg @1 {
    need old_p: process.Program@1
    need new_p: system.Program@1
    need opt_p: system.Program@1 optional

    /// Return places of both programs.
    tool places() -> String {
        return "\{old_p.place()}|\{new_p.place()}"
    }
}
"#,
    )
    .unwrap();
    let build_out = dir.join("out");
    let build = run_x(
        &[
            "build",
            "--json",
            "--out",
            build_out.to_str().unwrap(),
            dual.to_str().unwrap(),
        ],
        &root,
    );
    assert!(
        build.status.success(),
        "SP2 build --json failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    let bjson = String::from_utf8_lossy(&build.stdout);
    assert!(
        bjson.contains("old_p") && bjson.contains("new_p") && bjson.contains("opt_p") && bjson.contains("program"),
        "SP2 build json missing program keys: {bjson}"
    );

    // SP2: x run spec/examples/process_status.x without --allow-program prompts app=
    let example = root.join("spec").join("examples").join("process_status.x");
    let denied = run_x(&["run", example.to_str().unwrap(), "status"], &root);
    assert!(!denied.status.success(), "SP2 unpermitted x run should fail");
    let combined = format!(
        "{}\n{}",
        String::from_utf8_lossy(&denied.stdout),
        String::from_utf8_lossy(&denied.stderr)
    );
    assert!(
        combined.contains("--allow-program") && combined.contains("app="),
        "SP2 prompt should mention --allow-program app=, got: {combined}"
    );

    // SP1 negative: system.Program.run cannot return Result[process.Output, process.ProcessErr]
    let bad = dir.join("bad_prog.x");
    fs::write(
        &bad,
        r#"use std.process
use std.system

/// Bad program return mix.
strand BadProg @1 {
    need app: system.Program@1

    /// Wrong return type.
    tool go() -> Result[process.Output, process.ProcessErr] uses fire {
        const r = fire app.run(process.Call.of([])) compensate none
        return r
    }
}
"#,
    )
    .unwrap();
    assert!(
        !run_x(&["check", bad.to_str().unwrap()], &root).status.success(),
        "SP1 should reject mixing system.Program and process.Program result types"
    );

    // SP3-SP5: offline FakeSystemProgram via x test
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack sp_offline @0.1.0\n").unwrap();
    fs::write(
        pkg.join("app.x"),
        r#"use std.process
use std.system

/// Runner with two independent program keys.
strand Runner @1 {
    need p1: system.Program@1
    need p2: system.Program@1

    /// Return p1 place.
    tool where_is() -> String {
        return p1.place()
    }

    /// Execute p1 with args.
    /// args: command arguments
    tool exec(args: List[String]) -> Result[system.ProcessOutput, system.ProcessFailure] uses fire {
        const r = fire p1.run(process.Call.of(args)) compensate none
        return r
    }

    /// Execute p1 and propagate failure with ?.
    /// args: command arguments
    tool exec_status(args: List[String]) -> Result[system.ExitStatus, system.ProcessFailure] uses fire {
        const r = fire p1.run(process.Call.of(args)) compensate none
        const out = r?
        return ok(out.status)
    }
}
"#,
    )
    .unwrap();

    fs::write(
        pkg.join("app_test.x"),
        r#"use std.system
use std.testing

fn assert_true(cond: Bool, msg: String) {
    if not cond {
        fail(msg)
    }
}

test "SP3 SP4 SP5 FakeSystemProgram isolation, statuses, cuts, failures" {
    const p1 = weave testing.FakeSystemProgram as p1
    const p2 = weave testing.FakeSystemProgram as p2
    const r = weave Runner

    // SP3: place does not dequeue
    assert_true(cond: r.where_is() == "fake-program", msg: "place")
    assert_true(cond: p1.calls().len() == 0, msg: "no calls yet")

    // SP4: exited(0), exited(137), exited(4294967295), signaled(9), unknown + 4 cut combos
    p1.answer(system.ProcessOutput {
        status: system.ExitStatus.exited(0),
        out: "ok".bytes(),
        err: "".bytes(),
        out_cut: false,
        err_cut: false,
    })
    p1.answer(system.ProcessOutput {
        status: system.ExitStatus.exited(137),
        out: "".bytes(),
        err: "e".bytes(),
        out_cut: true,
        err_cut: false,
    })
    p1.answer(system.ProcessOutput {
        status: system.ExitStatus.exited(4294967295),
        out: "".bytes(),
        err: "".bytes(),
        out_cut: false,
        err_cut: true,
    })
    p1.answer(system.ProcessOutput {
        status: system.ExitStatus.signaled(9),
        out: "".bytes(),
        err: "".bytes(),
        out_cut: true,
        err_cut: true,
    })
    p1.answer(system.ProcessOutput {
        status: system.ExitStatus.unknown,
        out: "".bytes(),
        err: "".bytes(),
        out_cut: false,
        err_cut: false,
    })

    // SP5: planned failure
    p1.fail_next(system.ProcessFailure {
        cause: system.SystemErr {
            operation: "process.run",
            origin: system.Origin.os,
            kind: system.ErrorKind.timed_out,
            raw: system.RawCode.absent,
            progress: system.Progress.not_applicable,
            outcome_known: false,
            retry: system.Retry.unknown,
        },
        phase: system.ProcessPhase.running,
        state: system.ProcessState.started(system.ExitStatus.signaled(9)),
    })

    const ro1 = fire r.exec(["a"]) compensate none
    const o1 = ro1 else {
        fail("o1")
    }
    assert_true(cond: o1.is_ok() == true, msg: "o1 ok")
    assert_true(cond: o1.is_cut() == false, msg: "o1 cut")

    const ro2 = fire r.exec(["b"]) compensate none
    const o2 = ro2 else {
        fail("o2")
    }
    assert_true(cond: o2.is_ok() == false, msg: "o2 ok")
    assert_true(cond: o2.is_cut() == true, msg: "o2 cut")
    assert_true(cond: o2.status == system.ExitStatus.exited(137), msg: "o2 status")

    const ro3 = fire r.exec(["c"]) compensate none
    const o3 = ro3 else {
        fail("o3")
    }
    assert_true(cond: o3.is_ok() == false, msg: "o3 ok")
    assert_true(cond: o3.is_cut() == true, msg: "o3 cut")
    assert_true(cond: o3.status == system.ExitStatus.exited(4294967295), msg: "o3 status")

    const ro4 = fire r.exec(["d"]) compensate none
    const o4 = ro4 else {
        fail("o4")
    }
    assert_true(cond: o4.is_ok() == false, msg: "o4 ok")
    assert_true(cond: o4.is_cut() == true, msg: "o4 cut")
    assert_true(cond: o4.status == system.ExitStatus.signaled(9), msg: "o4 status")

    const ro5 = fire r.exec(["e"]) compensate none
    const o5 = ro5 else {
        fail("o5")
    }
    assert_true(cond: o5.is_ok() == false, msg: "o5 ok")
    assert_true(cond: o5.is_cut() == false, msg: "o5 cut")
    assert_true(cond: o5.status == system.ExitStatus.unknown, msg: "o5 status")

    // SP5: ? propagation preserves failure fields
    const rf = fire r.exec_status(["f"]) compensate none
    match rf {
        ok(_) => fail("expected failure")
        err(f) => {
            assert_true(cond: f.phase == system.ProcessPhase.running, msg: "phase")
            assert_true(cond: f.state == system.ProcessState.started(system.ExitStatus.signaled(9)), msg: "state")
            assert_true(cond: f.cause.kind == system.ErrorKind.timed_out, msg: "kind")
        }
    }

    // Empty queue -> unplanned
    const rg = fire r.exec(["g"]) compensate none
    match rg {
        ok(_) => fail("expected unplanned failure")
        err(f) => {
            assert_true(cond: f.phase == system.ProcessPhase.request, msg: "unplanned phase")
            assert_true(cond: f.state == system.ProcessState.not_started, msg: "unplanned state")
            assert_true(cond: f.cause.kind == system.ErrorKind.other("unplanned"), msg: "unplanned kind")
        }
    }
    assert_true(cond: p1.calls().len() == 7, msg: "p1 calls")
    assert_true(cond: p2.calls().len() == 0, msg: "p2 calls")
}
"#,
    )
    .unwrap();

    let tout = run_x(&["test", pkg.to_str().unwrap()], &root);
    assert!(
        tout.status.success(),
        "SP3-SP5 x test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&tout.stdout),
        String::from_utf8_lossy(&tout.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS1-system-program-claude.md SP6-SP8, OS1-system-program-codex.md SPR1-SPR7,
/// and OS1-process-errors-codex.md P171.1-P171.6 on real host (Windows + Linux).
#[test]
fn os1_system_program_sp6_to_sp8_spr_and_p171_host_runtime() {
    let root = workspace_root();
    let dir = temp_dir("os1_sp_host");
    let helper = build_helper_exe(&dir);
    let allowed_dir = dir.join("work_allowed");
    let unallowed_dir = dir.join("work_denied");
    let missing_dir = dir.join("work_missing_999");
    fs::create_dir_all(&allowed_dir).unwrap();
    fs::create_dir_all(&unallowed_dir).unwrap();
    let count_file = dir.join("launch_count.txt");

    let src = dir.join("prog_probe.x");
    fs::write(
        &src,
        r#"use std.fs
use std.json
use std.process
use std.system

/// Host probe for system.Program and process.Program.
strand ProgProbe @1 {
    need app: system.Program@1
    need old_app: process.Program@1
    need dir_new: system.Folder@1
    need dir_old: fs.Folder@1

    /// Return places without running.
    tool check_place_only() -> String {
        return "\{app.place()}|\{old_app.place()}"
    }

    /// Run helper with command.
    /// count_arg: launch counter flag
    /// cmd: subcommand
    tool run_cmd(count_arg: String, cmd: String) -> String uses fire {
        const r = fire app.run(process.Call.of([count_arg, cmd])) compensate none
        return match r {
            ok(o) => {
                const st = json.encode(o.status)
                return "OK|\{o.is_ok()}|\{o.out.len()}|\{o.err.len()}|\{o.out_cut}|\{o.err_cut}|\{o.is_cut()}|\{st}"
            }
            err(f) => "ERR|\{json.encode(f)}"
        }
    }

    /// Run with zero timeout.
    /// count_arg: launch counter flag
    tool run_zero_timeout(count_arg: String) -> String uses fire {
        const call = process.Call {
            args: [count_arg, "ok"],
            folder: none,
            input: "".bytes(),
            limit: 0ms,
        }
        const r = fire app.run(call) compensate none
        return match r {
            ok(_) => "UNEXPECTED_OK"
            err(f) => json.encode(f)
        }
    }

    /// Run with NUL byte in arg.
    /// count_arg: launch counter flag
    tool run_nul_arg(count_arg: String) -> String uses fire {
        const r = fire app.run(process.Call.of([count_arg, "a\u{0}b"])) compensate none
        return match r {
            ok(_) => "UNEXPECTED_OK"
            err(f) => json.encode(f)
        }
    }

    /// Run sleeping helper with 150ms timeout.
    /// count_arg: launch counter flag
    tool run_running_timeout(count_arg: String) -> String uses fire {
        const call = process.Call {
            args: [count_arg, "sleep"],
            folder: none,
            input: "".bytes(),
            limit: 150ms,
        }
        const r = fire app.run(call) compensate none
        return match r {
            ok(_) => "UNEXPECTED_OK"
            err(f) => json.encode(f)
        }
    }

    /// Run in allowed and unallowed working directories.
    /// count_arg: launch counter flag
    /// bad_existing: unallowed existing dir
    /// bad_missing: unallowed missing dir
    tool run_in_dirs(count_arg: String, bad_existing: String, bad_missing: String) -> String uses fire {
        const c1 = process.Call {
            args: [count_arg, "pwd"],
            folder: some(dir_new.place()),
            input: "".bytes(),
            limit: 10s,
        }
        const c2 = process.Call {
            args: [count_arg, "pwd"],
            folder: some(dir_old.place()),
            input: "".bytes(),
            limit: 10s,
        }
        const c3 = process.Call {
            args: [count_arg, "pwd"],
            folder: some(bad_existing),
            input: "".bytes(),
            limit: 10s,
        }
        const c4 = process.Call {
            args: [count_arg, "pwd"],
            folder: some(bad_missing),
            input: "".bytes(),
            limit: 10s,
        }
        const r1 = fire app.run(c1) compensate none
        const r2 = fire app.run(c2) compensate none
        const r3 = fire app.run(c3) compensate none
        const r4 = fire app.run(c4) compensate none
        const s1 = match r1 {
            ok(o) => "ok:\{o.is_ok()}"
            err(f) => json.encode(f)
        }
        const s2 = match r2 {
            ok(o) => "ok:\{o.is_ok()}"
            err(f) => json.encode(f)
        }
        const s3 = match r3 {
            ok(_) => "unexpected_ok"
            err(f) => json.encode(f)
        }
        const s4 = match r4 {
            ok(_) => "unexpected_ok"
            err(f) => json.encode(f)
        }
        return "\{s1}|||\{s2}|||\{s3}|||\{s4}"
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
        "build prog_probe failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );
    let xs = out_dir.join("prog_probe.ProgProbe.xs");

    let allow_app = format!("prog_probe.ProgProbe.app={}", helper.display());
    let allow_old = format!("prog_probe.ProgProbe.old_app={}", helper.display());
    let allow_dnew = format!("prog_probe.ProgProbe.dir_new={}", allowed_dir.display());
    let allow_dold = format!("prog_probe.ProgProbe.dir_old={}", allowed_dir.display());
    let count_arg = format!("--count={}", count_file.display());

    let call = |tool: &str, json_args: serde_json::Value| -> String {
        let spec = format!("1.{tool}={}", json_args);
        let args = vec![
            "--allow-program",
            &allow_app,
            "--allow-program",
            &allow_old,
            "--allow-read",
            &allow_dnew,
            "--allow-read",
            &allow_dold,
            xs.to_str().unwrap(),
            "--call-json",
            &spec,
        ];
        let out = run_xhost(&args, &root);
        assert!(
            out.status.success(),
            "xhost {tool} failed:\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let raw = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let rhs = raw.split_once(" = ").map(|(_, v)| v).unwrap_or(&raw);
        serde_json::from_str(rhs).unwrap_or_else(|_| rhs.to_string())
    };

    // place() does not launch
    let _ = call("check_place_only", serde_json::json!({}));
    assert!(!count_file.exists(), "SPR1 place() must not launch program");

    // Zero timeout -> phase=request, state=not_started, timed_out, 0 launches
    let zt = call("run_zero_timeout", serde_json::json!({"count_arg": count_arg}));
    assert!(
        zt.contains("\"request\"") && zt.contains("\"not_started\"") && zt.contains("\"timed_out\""),
        "SPR4/P171.2 zero timeout: {zt}"
    );
    assert!(!count_file.exists(), "zero timeout must not launch program");

    // NUL arg -> phase=request, state=not_started, 0 launches
    let na = call("run_nul_arg", serde_json::json!({"count_arg": count_arg}));
    assert!(
        na.contains("\"request\"") && na.contains("\"not_started\""),
        "SPR4/P171.2 NUL arg: {na}"
    );
    assert!(!count_file.exists(), "NUL arg must not launch program");

    // Exit 0 + binary stdout/stderr (4 bytes, 3 bytes)
    let ok0 = call("run_cmd", serde_json::json!({"count_arg": count_arg, "cmd": "ok"}));
    assert!(
        ok0.contains("OK|true|4|3|false|false|false") && ok0.contains("\"exited\":{\"code\":0}"),
        "SPR2/SPR3 exit 0 binary: {ok0}"
    );

    // Exit 23 -> ok with is_ok=false
    let e23 = call("run_cmd", serde_json::json!({"count_arg": count_arg, "cmd": "exit23"}));
    assert!(
        e23.contains("OK|false|") && e23.contains("\"exited\":{\"code\":23}"),
        "SPR2/P171.1 exit 23: {e23}"
    );

    // Exit 143 -> exited(143)
    let e143 = call("run_cmd", serde_json::json!({"count_arg": count_arg, "cmd": "exit143"}));
    assert!(
        e143.contains("OK|false|") && e143.contains("\"exited\":{\"code\":143}"),
        "SPR2/P171.1 exit 143: {e143}"
    );

    // Platform-specific: Windows high-bit u32 exit code vs Unix real SIGTERM(15)
    #[cfg(windows)]
    {
        let hi = call("run_cmd", serde_json::json!({"count_arg": count_arg, "cmd": "high_code"}));
        assert!(
            hi.contains("OK|false|") && hi.contains("3221225477"),
            "SPR2/P171.1 Windows high-bit u32 code must stay unsigned: {hi}"
        );
    }
    #[cfg(unix)]
    {
        let sig = call("run_cmd", serde_json::json!({"count_arg": count_arg, "cmd": "sig15"}));
        assert!(
            sig.contains("OK|false|") && sig.contains("\"signaled\":{\"number\":15}"),
            "SPR2/P171.1 Unix SIGTERM must be signaled(15), distinct from exited(143): {sig}"
        );
    }

    // Running timeout -> phase=running, state=started(...), timed_out
    let rt = call("run_running_timeout", serde_json::json!({"count_arg": count_arg}));
    assert!(
        rt.contains("\"running\"") && rt.contains("\"started\"") && rt.contains("\"timed_out\""),
        "SPR4/P171.5 running timeout: {rt}"
    );

    // Working directories: both system.Folder and fs.Folder allowed; unallowed existing & missing identical policy error without path leak
    let dirs = call(
        "run_in_dirs",
        serde_json::json!({
            "count_arg": count_arg,
            "bad_existing": unallowed_dir.to_string_lossy(),
            "bad_missing": missing_dir.to_string_lossy(),
        }),
    );
    let dparts: Vec<&str> = dirs.split("|||").collect();
    assert_eq!(dparts.len(), 4, "dirs output: {dirs}");
    assert!(dparts[0].contains("ok:true"), "system.Folder cwd failed: {}", dparts[0]);
    assert!(dparts[1].contains("ok:true"), "fs.Folder cwd failed: {}", dparts[1]);
    assert_eq!(
        dparts[2], dparts[3],
        "SPR5/P171.3 existing vs missing unallowed dir must not leak existence:\n{}\nvs\n{}",
        dparts[2], dparts[3]
    );
    assert!(
        dparts[2].contains("\"directory\"") && dparts[2].contains("\"policy\"") && dparts[2].contains("\"absent\""),
        "SPR5 directory error shape: {}",
        dparts[2]
    );
    assert!(
        !dparts[2].contains("work_denied") && !dparts[3].contains("work_missing_999"),
        "SPR5 leaked directory path: {}",
        dparts[2]
    );

    // Big stdout (> 16 MiB) -> out_cut=true, err_cut=false, is_cut=true
    let big = call("run_cmd", serde_json::json!({"count_arg": count_arg, "cmd": "big_out"}));
    assert!(
        big.contains("|true|false|true|"),
        "SPR3/P171.6 big stdout truncation expected out_cut=true, err_cut=false, is_cut=true: {big}"
    );

    // Launch count: 1(ok) + 1(exit23) + 1(exit143) + 1(high/sig) + 1(sleep) + 2(cwd ok) + 1(big_out) = 8
    let launches = fs::read_to_string(&count_file)
        .unwrap_or_default()
        .lines()
        .count();
    assert_eq!(launches, 8, "each real run must launch exactly once");

    // SP8/SPR1: Hot-swap (--replace) same key between process.Program@1 and system.Program@1
    let sv1_dir = dir.join("ps_src_1");
    let sv2_dir = dir.join("ps_src_2");
    fs::create_dir_all(&sv1_dir).unwrap();
    fs::create_dir_all(&sv2_dir).unwrap();
    let sv1 = sv1_dir.join("pswap.x");
    let sv2 = sv2_dir.join("pswap.x");
    fs::write(
        &sv1,
        r#"use std.process
/// Legacy swapper.
strand Swapper @1 {
    need p: process.Program@1
    /// Run exit23.
    tool go() -> String uses fire {
        const res = fire p.run(process.Call.of(["exit23"])) compensate none
        const r = res else {
            fail("run failed")
        }
        return "\{r.code}"
    }
}
"#,
    )
    .unwrap();
    fs::write(
        &sv2,
        r#"use std.process
use std.system
/// Structured swapper.
strand Swapper @1 {
    need p: system.Program@1
    /// Run exit23.
    tool go() -> String uses fire {
        const res = fire p.run(process.Call.of(["exit23"])) compensate none
        const r = res else {
            fail("run failed")
        }
        return match r.status {
            exited(c) => "\{c}"
            _ => "-1"
        }
    }
}
"#,
    )
    .unwrap();
    let so1 = dir.join("ps1");
    let so2 = dir.join("ps2");
    let b1 = run_x(&["build", "--out", so1.to_str().unwrap(), sv1.to_str().unwrap()], &root);
    assert!(b1.status.success(), "sv1 build failed: {}", String::from_utf8_lossy(&b1.stdout));
    let b2 = run_x(&["build", "--out", so2.to_str().unwrap(), sv2.to_str().unwrap()], &root);
    assert!(b2.status.success(), "sv2 build failed: {}", String::from_utf8_lossy(&b2.stdout));
    let pxs1 = so1.join("pswap.Swapper.xs");
    let pxs2 = so2.join("pswap.Swapper.xs");
    let allow_p = format!("pswap.Swapper.p={}", helper.display());
    let swap = run_xhost(
        &[
            "--allow-program",
            &allow_p,
            pxs1.to_str().unwrap(),
            "--replace",
            "1",
            pxs2.to_str().unwrap(),
            "--call-json",
            "1.go={}",
        ],
        &root,
    );
    assert!(
        swap.status.success(),
        "SP8/SPR1 hot-swap process.Program -> system.Program failed:\n{}",
        String::from_utf8_lossy(&swap.stderr)
    );
    assert!(
        String::from_utf8_lossy(&swap.stdout).contains("23"),
        "SP8 hot-swap unexpected output: {}",
        String::from_utf8_lossy(&swap.stdout)
    );

    let _ = fs::remove_dir_all(&dir);
}
