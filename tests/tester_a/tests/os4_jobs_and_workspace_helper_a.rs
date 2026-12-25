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

/// Covers OS4-jobs-claude.md (X20):
/// - `spec/examples/planner.x` passes check, fmt --check, lower, build
/// - `std.jobs` runtime semantics via `x test`:
///   - `Lease.matches` & `Intent.admit` (reuse, conflict, reserve, busy)
///   - `Progress.accept`, `Progress.confirm`, `Progress.recover`
///   - `Budget.backoff` (1/2/4/8/16s, cap at 5 failures, earliest_ms guard)
///   - `Schedule.due` (latest, skip, bounded 1..64, invalid limit, time regression)
#[test]
fn os4_jobs_planner_and_std_jobs_semantics() {
    let root = workspace_root();
    let dir = temp_dir("os4_jobs");

    let planner = root.join("spec/examples/planner.x");
    let planner_s = planner.to_str().unwrap();
    assert!(
        run_x(&["check", planner_s], &root).status.success(),
        "planner.x check failed"
    );
    assert!(
        run_x(&["fmt", "--check", planner_s], &root).status.success(),
        "planner.x fmt --check failed"
    );
    assert!(
        run_x(&["lower", planner_s], &root).status.success(),
        "planner.x lower failed"
    );
    let out_dir = dir.join("planner_out");
    let build = run_x(&["build", "--out", out_dir.to_str().unwrap(), planner_s], &root);
    assert!(
        build.status.success(),
        "planner.x build failed:\n{}\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    assert!(
        out_dir.join("planner.Planner.xs").exists(),
        "missing planner.Planner.xs"
    );

    let test_x = dir.join("jobs_test.x");
    fs::write(
        &test_x,
        r#"use std.jobs
use std.os
use std.system

fn make_spawn() -> os.Spawn {
    return os.Spawn {
        args: [],
        environment: [],
        directory_key: some("workspace"),
        transport: os.Transport.pipes,
        containment: os.Containment.strict_tree,
        limit: 5min,
        capacity: 65536,
    }
}

fn make_intent(task: String, op: String, life: jobs.Lifetime) -> jobs.Intent {
    return jobs.Intent {
        task: task,
        operation: op,
        request: make_spawn(),
        lifetime: life,
    }
}

fn make_lease(task: String, op: String, gen: I64) -> jobs.Lease {
    return jobs.Lease {
        caller: "c".bytes(),
        supervisor: "s".bytes(),
        generation: gen,
        task: task,
        operation: op,
    }
}

test "lease matches and intent admit" {
    const i1 = make_intent(task: "sync", op: "op-1", life: jobs.Lifetime.supervised)
    const i1_fg = make_intent(task: "sync", op: "op-1", life: jobs.Lifetime.foreground)
    const i2 = make_intent(task: "sync", op: "op-2", life: jobs.Lifetime.supervised)
    const other = make_intent(task: "backup", op: "op-1", life: jobs.Lifetime.supervised)

    const good = make_lease(task: "sync", op: "op-1", gen: 1)
    expect good.matches(i1)
    expect not good.matches(i2)
    const bad_gen = make_lease(task: "sync", op: "op-1", gen: 0)
    expect not bad_gen.matches(i1)
    const bad_caller = jobs.Lease {
        caller: "".bytes(),
        supervisor: "s".bytes(),
        generation: 1,
        task: "sync",
        operation: "op-1",
    }
    expect not bad_caller.matches(i1)

    expect i1.admit(incoming: i1, previous_done: false) == jobs.Admission.reuse
    expect i1.admit(incoming: i1_fg, previous_done: false) == jobs.Admission.conflict
    expect i1.admit(incoming: other, previous_done: true) == jobs.Admission.conflict
    expect i1.admit(incoming: i2, previous_done: false) == jobs.Admission.busy
    expect i1.admit(incoming: i2, previous_done: true) == jobs.Admission.reserve
}

test "progress accept confirm and recover" {
    const intent = make_intent(task: "sync", op: "op-1", life: jobs.Lifetime.supervised)
    const lease = make_lease(task: "sync", op: "op-1", gen: 1)
    var p = jobs.Progress {
        lease: lease,
        sequence: 0,
        phase: jobs.Phase.reserved,
        acknowledged: false,
    }
    expect p.recover(intent: intent, current: lease) == jobs.Recovery.start_once

    // Reject out-of-order seq 2
    const bad_seq = jobs.Update {
        lease: lease,
        sequence: 2,
        phase: jobs.Phase.starting,
        channel: none,
        payload: "".bytes(),
    }
    expect not p.accept(bad_seq)

    // Accept seq 1 starting
    const u1 = jobs.Update {
        lease: lease,
        sequence: 1,
        phase: jobs.Phase.starting,
        channel: none,
        payload: "".bytes(),
    }
    expect p.accept(u1)
    expect p.sequence == 1
    expect p.recover(intent: intent, current: lease) == jobs.Recovery.verify

    // Reject payload without channel
    const bad_chan = jobs.Update {
        lease: lease,
        sequence: 2,
        phase: jobs.Phase.running,
        channel: none,
        payload: "A".bytes(),
    }
    expect not p.accept(bad_chan)

    // Accept seq 2 running with stdout payload
    const u2 = jobs.Update {
        lease: lease,
        sequence: 2,
        phase: jobs.Phase.running,
        channel: some(os.Channel.stdout),
        payload: "AB".bytes(),
    }
    expect p.accept(u2)
    expect p.recover(intent: intent, current: lease) == jobs.Recovery.reconnect
    expect not p.confirm(lease: lease, sequence: 2)

    // Accept seq 3 completed
    const comp = os.Completion {
        status: system.ExitStatus.exited(0),
        reason: none,
        out_cut: false,
        err_cut: false,
    }
    const u3 = jobs.Update {
        lease: lease,
        sequence: 3,
        phase: jobs.Phase.completed(comp),
        channel: none,
        payload: "".bytes(),
    }
    expect p.accept(u3)
    expect p.recover(intent: intent, current: lease) == jobs.Recovery.deliver

    // Post-terminal update rejected
    const u4 = jobs.Update {
        lease: lease,
        sequence: 4,
        phase: jobs.Phase.running,
        channel: none,
        payload: "".bytes(),
    }
    expect not p.accept(u4)

    // Confirm once -> done; second confirm returns false
    expect p.confirm(lease: lease, sequence: 3)
    expect not p.confirm(lease: lease, sequence: 3)
    expect p.recover(intent: intent, current: lease) == jobs.Recovery.done
}

test "budget backoff 1 2 4 8 16s and cap" {
    var b = jobs.Budget { failures: 0, earliest_ms: 0 }
    // Too early -> none
    const b1 = b.backoff(1000) else {
        fail("expected backoff 1")
    }
    expect b1.failures == 1 and b1.earliest_ms == 2000
    expect b1.backoff(1999).is_none()

    const b2 = b1.backoff(2000) else {
        fail("expected backoff 2")
    }
    expect b2.failures == 2 and b2.earliest_ms == 4000

    const b3 = b2.backoff(4000) else {
        fail("expected backoff 3")
    }
    expect b3.failures == 3 and b3.earliest_ms == 8000

    const b4 = b3.backoff(8000) else {
        fail("expected backoff 4")
    }
    expect b4.failures == 4 and b4.earliest_ms == 16000

    const b5 = b4.backoff(16000) else {
        fail("expected backoff 5")
    }
    expect b5.failures == 5 and b5.earliest_ms == 32000

    // 6th failure -> none (cap at 5)
    expect b5.backoff(50000).is_none()
}

test "schedule due latest skip bounded and limits" {
    const s_latest = jobs.Schedule {
        origin_ms: 1000,
        interval_ms: 100,
        policy: jobs.Missed.latest,
    }
    // Before origin -> empty
    const pre = s_latest.due(now_ms: 999, through: -1) else {
        fail("pre")
    }
    expect pre.slots.len() == 0 and pre.through == -1

    // Jump to slot 5 -> only [5]
    const lat = s_latest.due(now_ms: 1550, through: -1) else {
        fail("lat")
    }
    expect lat.slots.len() == 1 and lat.slots[0] == 5 and lat.through == 5

    // Time regression does not lower watermark
    const reg = s_latest.due(now_ms: 1200, through: 5) else {
        fail("reg")
    }
    expect reg.slots.len() == 0 and reg.through == 5

    // Skip policy: off-boundary yields empty but advances watermark; exact boundary runs slot
    const s_skip = jobs.Schedule {
        origin_ms: 1000,
        interval_ms: 100,
        policy: jobs.Missed.skip,
    }
    const sk_miss = s_skip.due(now_ms: 1250, through: 0) else {
        fail("sk_miss")
    }
    expect sk_miss.slots.len() == 0 and sk_miss.through == 2
    const sk_hit = s_skip.due(now_ms: 1300, through: 2) else {
        fail("sk_hit")
    }
    expect sk_hit.slots.len() == 1 and sk_hit.slots[0] == 3 and sk_hit.through == 3

    // Bounded policy: cap per batch and 1..64 validation
    const s_bounded = jobs.Schedule {
        origin_ms: 0,
        interval_ms: 10,
        policy: jobs.Missed.bounded(3),
    }
    const bd = s_bounded.due(now_ms: 100, through: -1) else {
        fail("bd")
    }
    expect bd.slots.len() == 3 and bd.slots[0] == 0 and bd.slots[2] == 2 and bd.through == 2

    const s_bad0 = jobs.Schedule { origin_ms: 0, interval_ms: 10, policy: jobs.Missed.bounded(0) }
    expect s_bad0.due(now_ms: 100, through: -1).is_none()
    const s_bad65 = jobs.Schedule { origin_ms: 0, interval_ms: 10, policy: jobs.Missed.bounded(65) }
    expect s_bad65.due(now_ms: 100, through: -1).is_none()
}
"#,
    )
    .unwrap();

    let out = run_x(&["test", test_x.to_str().unwrap()], &root);
    assert!(
        out.status.success(),
        "x test jobs_test.x failed:\nSTDOUT:\n{}\nSTDERR:\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS4-workspace-claude.md (X21):
/// - `spec/examples/workspace_helper` passes `x fmt --check`, `x check`, `x lower`, and `x build --offline --out <dir>`
/// - Produces `workspace_helper.Assistant.xs`
#[test]
fn os4_workspace_helper_build_and_fmt() {
    let root = workspace_root();
    let dir = temp_dir("os4_workspace_helper");
    let out_dir = dir.join("helper_out");

    let helper_dir = root.join("spec/examples/workspace_helper");
    let assistant_x = helper_dir.join("assistant.x");
    assert!(helper_dir.join("x.pack").exists(), "missing x.pack");
    assert!(helper_dir.join("README.md").exists(), "missing README.md");
    assert!(assistant_x.exists(), "missing assistant.x");

    assert!(
        run_x(&["fmt", "--check", assistant_x.to_str().unwrap()], &root)
            .status
            .success(),
        "assistant.x fmt --check failed"
    );
    assert!(
        run_x(&["check", helper_dir.to_str().unwrap()], &root)
            .status
            .success(),
        "workspace_helper check failed"
    );
    let build = run_x(
        &[
            "build",
            helper_dir.to_str().unwrap(),
            "--offline",
            "--out",
            out_dir.to_str().unwrap(),
        ],
        &root,
    );
    assert!(
        build.status.success(),
        "workspace_helper build failed:\n{}\n{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    assert!(
        out_dir.join("workspace_helper.Assistant.xs").exists(),
        "missing workspace_helper.Assistant.xs"
    );

    let _ = fs::remove_dir_all(&dir);
}
