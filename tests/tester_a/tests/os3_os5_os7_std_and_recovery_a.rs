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

/// Covers OS3-os-claude.md (X13), OS3-progress-claude.md (X42), OS5-window-claude.md (X41),
/// and OS7-recovery-claude.md (X45):
/// - Examples startup_info.x & window_input.x check/fmt/lower/build
/// - ide/recovery package check/lower
/// - Comprehensive `x test` verifying Progress.remaining_bytes, SystemErr.wait_for_ready,
///   ProcessFailure.confirmed_not_started, std.os.OsString, and std.window.View state machine.
#[test]
fn os3_os5_os7_std_examples_progress_window_os_and_recovery() {
    let root = workspace_root();
    let dir = temp_dir("os3_os5_os7");

    // 1. Check examples & ide/recovery package
    for ex in ["spec/examples/startup_info.x", "spec/examples/window_input.x"] {
        let p = root.join(ex);
        let s = p.to_str().unwrap();
        assert!(run_x(&["check", s], &root).status.success(), "{ex} check failed");
        assert!(run_x(&["fmt", "--check", s], &root).status.success(), "{ex} fmt failed");
        assert!(run_x(&["lower", s], &root).status.success(), "{ex} lower failed");
        let o = dir.join(format!("out_{}", p.file_stem().unwrap().to_string_lossy()));
        assert!(
            run_x(&["build", "--out", o.to_str().unwrap(), s], &root).status.success(),
            "{ex} build failed"
        );
    }

    let rec = root.join("ide/recovery");
    assert!(
        run_x(&["check", rec.to_str().unwrap()], &root).status.success(),
        "X45 ide/recovery x check failed"
    );
    let rec_out = dir.join("rec_lower");
    assert!(
        run_x(&["lower", "--out", rec_out.to_str().unwrap(), rec.to_str().unwrap()], &root)
            .status
            .success(),
        "X45 ide/recovery x lower failed"
    );

    // 2. Run X unit tests for X42 (progress/wait_for_ready/confirmed_not_started),
    //    X13 (std.os.OsString), and X41 (std.window.View)
    let pkg = dir.join("std_tests");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack std_os_win_prog @0.1.0\n").unwrap();
    fs::write(
        pkg.join("checks_test.x"),
        r#"use std.os
use std.system
use std.window

fn assert_true(cond: Bool, msg: String) {
    if not cond {
        fail(msg)
    }
}

test "X42 Progress.remaining_bytes, SystemErr.wait_for_ready, ProcessFailure.confirmed_not_started" {
    // remaining_bytes boundaries
    assert_true(cond: system.Progress.not_applicable.remaining_bytes().is_none(), msg: "na")
    assert_true(cond: system.Progress.unknown.remaining_bytes().is_none(), msg: "unk")
    assert_true(cond: system.Progress.bytes(requested: some(10), completed: some(4)).remaining_bytes() == some(6), msg: "partial")
    assert_true(cond: system.Progress.bytes(requested: some(10), completed: some(10)).remaining_bytes() == some(0), msg: "equal")
    assert_true(cond: system.Progress.bytes(requested: some(0), completed: some(0)).remaining_bytes() == some(0), msg: "zero")
    assert_true(cond: system.Progress.bytes(requested: some(4), completed: some(10)).remaining_bytes().is_none(), msg: "inverted")
    assert_true(cond: system.Progress.bytes(requested: some(10), completed: some(-1)).remaining_bytes().is_none(), msg: "neg done")
    assert_true(cond: system.Progress.bytes(requested: some(9223372036854775807), completed: some(0)).remaining_bytes() == some(9223372036854775807), msg: "max")

    // wait_for_ready: only outcome_known + Retry.when_ready + (would_block|busy) + completed=some(0) + requested>0
    const wb_ok = system.SystemErr {
        operation: "io.write",
        origin: system.Origin.os,
        kind: system.ErrorKind.would_block,
        raw: system.RawCode.absent,
        progress: system.Progress.bytes(requested: some(16), completed: some(0)),
        outcome_known: true,
        retry: system.Retry.when_ready,
    }
    assert_true(cond: wb_ok.wait_for_ready() == true, msg: "wb_ok")

    const wb_unknown = system.SystemErr {
        operation: "io.write",
        origin: system.Origin.os,
        kind: system.ErrorKind.would_block,
        raw: system.RawCode.absent,
        progress: system.Progress.bytes(requested: some(16), completed: some(0)),
        outcome_known: false,
        retry: system.Retry.when_ready,
    }
    assert_true(cond: wb_unknown.wait_for_ready() == false, msg: "wb_unknown")

    const pipe_err = system.SystemErr {
        operation: "io.write",
        origin: system.Origin.os,
        kind: system.ErrorKind.broken_pipe,
        raw: system.RawCode.present(domain: "errno", code: 32),
        progress: system.Progress.bytes(requested: some(16), completed: some(0)),
        outcome_known: true,
        retry: system.Retry.when_ready,
    }
    assert_true(cond: pipe_err.wait_for_ready() == false, msg: "broken_pipe")

    // confirmed_not_started
    const base_cause = system.SystemErr {
        operation: "process.run",
        origin: system.Origin.policy,
        kind: system.ErrorKind.permission_denied,
        raw: system.RawCode.absent,
        progress: system.Progress.not_applicable,
        outcome_known: true,
        retry: system.Retry.no,
    }
    const dir_fail = system.ProcessFailure {
        cause: base_cause,
        phase: system.ProcessPhase.directory,
        state: system.ProcessState.not_started,
    }
    assert_true(cond: dir_fail.confirmed_not_started() == true, msg: "dir_fail")

    const run_fail = system.ProcessFailure {
        cause: base_cause,
        phase: system.ProcessPhase.running,
        state: system.ProcessState.not_started,
    }
    assert_true(cond: run_fail.confirmed_not_started() == false, msg: "contradictory running phase")

    const started_fail = system.ProcessFailure {
        cause: base_cause,
        phase: system.ProcessPhase.launch,
        state: system.ProcessState.started(system.ExitStatus.unknown),
    }
    assert_true(cond: started_fail.confirmed_not_started() == false, msg: "started")
}

test "X13 std.os.OsString strict, display, surrogate and invalid UTF-8" {
    const w_ok = os.wide("你好")
    assert_true(cond: w_ok.strict() == some("你好"), msg: "wide strict")
    assert_true(cond: w_ok.display() == "你好", msg: "wide display")

    // Unpaired UTF-16 surrogate: strict() returns none, display() replaces with U+FFFD
    const bad_u16 = os.OsString.windows([55296, 65])
    assert_true(cond: bad_u16.strict().is_none(), msg: "surrogate strict none")
    assert_true(cond: bad_u16.display() == "\u{fffd}A", msg: "surrogate display")

    // Two distinct invalid UTF-8 Linux strings can display identically yet remain unequal
    const raw1 = "你".bytes().slice(start: 0, end: 1)
    const raw2 = "你".bytes().slice(start: 1, end: 2)
    const bad_l1 = os.OsString.linux(raw1)
    const bad_l2 = os.OsString.linux(raw2)
    assert_true(cond: bad_l1.strict().is_none(), msg: "linux invalid strict")
    assert_true(cond: bad_l1 != bad_l2, msg: "distinct raw bytes stay unequal")
}

test "X41 std.window Size, begin, sequence ordering, IME commit, blur, and single close" {
    const good_size = window.Size { width: 800, height: 600, scale: 1000 }
    assert_true(cond: good_size.valid() == true, msg: "good size")
    assert_true(cond: (window.Size { width: 0, height: 600, scale: 1000 }).valid() == false, msg: "zero width")
    assert_true(cond: (window.Size { width: 800, height: 600, scale: 249 }).valid() == false, msg: "low scale")
    assert_true(cond: (window.Size { width: 800, height: 600, scale: 8001 }).valid() == false, msg: "high scale")

    assert_true(cond: window.begin(id: window.WindowId(0), size: good_size).is_none(), msg: "zero id")
    const init_v = window.begin(id: window.WindowId(1), size: good_size) else {
        fail("begin failed")
    }
    var win_state = init_v

    // Wrong window ID ignored
    const a_other = win_state.receive(window.Message {
        id: window.WindowId(2),
        sequence: 1,
        input: window.Input.commit("wrong"),
    })
    assert_true(cond: a_other == window.Action.ignored, msg: "wrong id ignored")

    // Focus -> composing -> blur clears composition -> focus -> commit Chinese once -> duplicate seq ignored
    const a_foc = win_state.receive(window.Message {
        id: window.WindowId(1),
        sequence: 1,
        input: window.Input.focus(true),
    })
    assert_true(cond: a_foc == window.Action.changed and win_state.focused, msg: "focus on")

    const a1 = win_state.receive(window.Message {
        id: window.WindowId(1),
        sequence: 2,
        input: window.Input.composing("ni"),
    })
    assert_true(cond: a1 == window.Action.changed and win_state.composition == "ni", msg: "composing")

    const a2 = win_state.receive(window.Message {
        id: window.WindowId(1),
        sequence: 3,
        input: window.Input.focus(false),
    })
    assert_true(cond: a2 == window.Action.changed and win_state.composition == "", msg: "blur clears composition")

    const a_foc2 = win_state.receive(window.Message {
        id: window.WindowId(1),
        sequence: 4,
        input: window.Input.focus(true),
    })
    assert_true(cond: a_foc2 == window.Action.changed and win_state.focused, msg: "focus on 2")

    const a3 = win_state.receive(window.Message {
        id: window.WindowId(1),
        sequence: 5,
        input: window.Input.commit("中文"),
    })
    assert_true(cond: a3 == window.Action.submit("中文"), msg: "chinese commit")

    // Regressed or duplicate sequence ignored
    const a_dup = win_state.receive(window.Message {
        id: window.WindowId(1),
        sequence: 5,
        input: window.Input.commit("重复"),
    })
    assert_true(cond: a_dup == window.Action.ignored, msg: "dup seq ignored")

    // Close requested, then closed ends once, subsequent messages ignored
    const a_req = win_state.receive(window.Message {
        id: window.WindowId(1),
        sequence: 6,
        input: window.Input.close_requested,
    })
    assert_true(cond: a_req == window.Action.request_close, msg: "request_close")

    const a_end = win_state.receive(window.Message {
        id: window.WindowId(1),
        sequence: 7,
        input: window.Input.closed,
    })
    assert_true(cond: a_end == window.Action.ended and win_state.closed, msg: "ended")

    const a_late = win_state.receive(window.Message {
        id: window.WindowId(1),
        sequence: 8,
        input: window.Input.closed,
    })
    assert_true(cond: a_late == window.Action.ignored, msg: "late closed ignored")
}
"#,
    )
    .unwrap();

    let tout = run_x(&["test", pkg.to_str().unwrap()], &root);
    assert!(
        tout.status.success(),
        "X42/X13/X41 x test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&tout.stdout),
        String::from_utf8_lossy(&tout.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}
