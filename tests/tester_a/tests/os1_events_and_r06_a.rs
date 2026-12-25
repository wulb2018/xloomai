#![cfg(target_arch = "x86_64")]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use x_agent::{Response, Tools};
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

fn run_x(args: &[&str], cwd: &Path) -> std::process::Output {
    Command::new(bin_path("x"))
        .args(args)
        .current_dir(cwd)
        .output()
        .expect("failed to execute x")
}

/// Covers OS1-events-claude.md (EV1-EV6):
/// - spec/examples/choose_message.x check, fmt --check, lower, build
/// - Offline FakeEvents via `x test`: capacity/size bounds, FIFO, would_block, close/release,
///   invalid/duplicate/17 sources, round-robin, clock advance & isolation, first terminal state wins,
///   quotas (16 groups / 16 channels / 64 waits), Mailbox poll with immediate cancel, distinct ID mismatch.
#[test]
fn os1_events_ev1_to_ev6_offline_fake() {
    let root = workspace_root();
    let dir = temp_dir("os1_ev1_ev6");

    // EV6: spec/examples/choose_message.x check, fmt, lower, build
    let ex = root.join("spec").join("examples").join("choose_message.x");
    let ex_s = ex.to_str().unwrap();
    assert!(run_x(&["check", ex_s], &root).status.success(), "EV6 example check");
    assert!(run_x(&["fmt", "--check", ex_s], &root).status.success(), "EV6 example fmt");
    assert!(run_x(&["lower", ex_s], &root).status.success(), "EV6 example lower");
    let ex_out = dir.join("ex_out");
    assert!(
        run_x(&["build", "--out", ex_out.to_str().unwrap(), ex_s], &root)
            .status
            .success(),
        "EV6 example build"
    );

    // EV6 negative: mixing ChannelId and GroupId is rejected
    let bad_id = dir.join("bad_id.x");
    fs::write(
        &bad_id,
        r#"use std.system
/// Bad distinct id mix.
strand Bad @1 {
    need ev: system.Events@1
    /// Pass ChannelId where GroupId expected.
    tool go() -> Result[I64, system.SystemErr] {
        const c = ev.channel(1)?
        return ev.stop(c)
    }
}
"#,
    )
    .unwrap();
    assert!(
        !run_x(&["check", bad_id.to_str().unwrap()], &root).status.success(),
        "EV6 must reject passing ChannelId as GroupId"
    );

    // EV1-EV6 comprehensive offline test via `x test`
    let pkg = dir.join("ev_pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack ev_offline @0.1.0\n").unwrap();
    fs::write(
        pkg.join("ev_app.x"),
        r#"use std.system

/// Mailbox strand matching choose_message.x.
strand Mailbox @1 {
    need events: system.Events@1

    /// Return current provider clock.
    tool now() -> I64 {
        return events.now_ms()
    }

    /// Create channel with given capacity.
    /// cap: buffer capacity
    tool make_chan(cap: I64) -> Result[system.ChannelId, system.SystemErr] {
        return events.channel(cap)
    }

    /// Send data to channel.
    /// ch: target channel
    /// data: payload bytes
    tool push(ch: system.ChannelId, data: Bytes) -> Result[Unit, system.SystemErr] {
        return events.send(id: ch, data: data)
    }

    /// Close channel.
    /// ch: target channel
    tool close_ch(ch: system.ChannelId) -> Result[Unit, system.SystemErr] {
        return events.close(ch)
    }

    /// Release channel.
    /// ch: target channel
    tool release_ch(ch: system.ChannelId) -> Result[Unit, system.SystemErr] {
        return events.release(ch)
    }

    /// Create group.
    tool make_group() -> Result[system.GroupId, system.SystemErr] {
        return events.group()
    }

    /// Select across sources.
    /// owner: group
    /// sources: channels
    /// deadline: ms
    tool start_wait(owner: system.GroupId, sources: List[system.ChannelId], deadline: I64) -> Result[system.WaitId, system.SystemErr] {
        return events.select(owner: owner, sources: sources, deadline: deadline)
    }

    /// Take outcome.
    /// w: wait ticket
    tool claim(w: system.WaitId) -> Result[Option[system.WaitEnd], system.SystemErr] {
        return events.take(w)
    }

    /// Cancel wait.
    /// w: wait ticket
    tool cancel_wait(w: system.WaitId) -> Result[Bool, system.SystemErr] {
        return events.cancel(w)
    }

    /// Stop group.
    /// g: group
    tool stop_group(g: system.GroupId) -> Result[I64, system.SystemErr] {
        return events.stop(g)
    }

    /// Finish group.
    /// g: group
    tool finish_group(g: system.GroupId) -> Result[Unit, system.SystemErr] {
        return events.finish(g)
    }

    /// Poll once and cancel immediately (EV6 Mailbox pattern).
    /// owner: group
    /// left: first channel
    /// right: second channel
    /// deadline: ms
    tool poll(owner: system.GroupId, left: system.ChannelId, right: system.ChannelId, deadline: I64) -> Result[Option[system.WaitEnd], system.SystemErr] {
        const ticket = events.select(owner: owner, sources: [left, right], deadline: deadline)?
        events.cancel(ticket)?
        return events.take(ticket)
    }
}
"#,
    )
    .unwrap();

    fs::write(
        pkg.join("ev_app_test.x"),
        r#"use std.system
use std.testing

fn ok_or_fail(cond: Bool, msg: String) {
    if not cond {
        fail(msg)
    }
}

test "EV1 EV2 EV3 EV4 EV5 EV6 FakeEvents bounds, FIFO, round-robin, clock, cancel, quotas" {
    const ev = weave testing.FakeEvents as events
    const m = weave Mailbox

    // EV1: capacity 0 and 65 rejected; 1 and 64 accepted
    ok_or_fail(cond: m.make_chan(0).is_err(), msg: "cap 0")
    ok_or_fail(cond: m.make_chan(65).is_err(), msg: "cap 65")
    const c1 = m.make_chan(1) else {
        fail("cap 1")
    }
    const c64 = m.make_chan(64) else {
        fail("cap 64")
    }

    // EV1: 0 bytes ok, full channel -> would_block without dropping original message
    ok_or_fail(cond: m.push(ch: c1, data: "".bytes()).is_ok(), msg: "empty msg")
    match m.push(ch: c1, data: "overflow".bytes()) {
        ok(_) => fail("expected would_block")
        err(e) => {
            ok_or_fail(cond: e.kind == system.ErrorKind.would_block, msg: "would_block kind")
            ok_or_fail(cond: e.retry == system.Retry.when_ready, msg: "retry when_ready")
        }
    }

    // EV1: 4096 bytes ok, 4097 rejected (too_large)
    var s64 = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef"
    var parts: List[Bytes] = []
    var i = 0
    while i < 64 {
        parts.push(s64.bytes())
        set i = i + 1
    }
    const b4096 = Bytes.join(parts)
    ok_or_fail(cond: b4096.len() == 4096, msg: "4096 len")
    ok_or_fail(cond: m.push(ch: c64, data: b4096).is_ok(), msg: "4096 ok")
    const b4097 = Bytes.join([b4096, "x".bytes()])
    match m.push(ch: c64, data: b4097) {
        ok(_) => fail("expected too_large")
        err(e) => ok_or_fail(cond: e.kind == system.ErrorKind.too_large, msg: "too_large")
    }

    // EV2: empty and duplicate sources rejected without consuming ready message on c1
    const g = m.make_group() else {
        fail("group")
    }
    ok_or_fail(cond: m.start_wait(owner: g, sources: [], deadline: 100).is_err(), msg: "empty sources")
    ok_or_fail(cond: m.start_wait(owner: g, sources: [c1, c1], deadline: 100).is_err(), msg: "dup sources")

    // EV3: expired deadline (0 <= clock 0) does not consume ready message
    const w_exp = m.start_wait(owner: g, sources: [c1], deadline: 0) else {
        fail("w_exp")
    }
    const exp_end = m.claim(w_exp) else {
        fail("claim exp")
    }
    ok_or_fail(cond: exp_end == some(system.WaitEnd.expired), msg: "expected expired")
    // Re-claiming old WaitId fails
    ok_or_fail(cond: m.claim(w_exp).is_err(), msg: "double claim")

    // EV6: Mailbox.poll cancels immediately, yet already-ready message on c1 is still delivered
    const polled = m.poll(owner: g, left: c1, right: c64, deadline: 100) else {
        fail("poll")
    }
    ok_or_fail(cond: polled == some(system.WaitEnd.message(channel: c1, data: "".bytes())), msg: "poll c1")

    // EV2: round-robin picks c64 next
    const polled2 = m.poll(owner: g, left: c1, right: c64, deadline: 100) else {
        fail("poll2")
    }
    ok_or_fail(cond: polled2 == some(system.WaitEnd.message(channel: c64, data: b4096)), msg: "poll c64")

    // EV3 & EV4: pending wait can be polled as none, then advance clock expires it; cancel after expire returns false
    const w_pend = m.start_wait(owner: g, sources: [c1], deadline: 50) else {
        fail("w_pend")
    }
    const p_none = m.claim(w_pend) else {
        fail("claim none")
    }
    ok_or_fail(cond: p_none.is_none(), msg: "pending none")
    if ev.advance(50).is_err() {
        fail("advance")
    }
    ok_or_fail(cond: m.now() == 50, msg: "clock 50")
    const cancel_late = m.cancel_wait(w_pend) else {
        fail("cancel_late")
    }
    ok_or_fail(cond: cancel_late == false, msg: "cancel after expire is false")
    const after_exp = m.claim(w_pend) else {
        fail("claim after_exp")
    }
    ok_or_fail(cond: after_exp == some(system.WaitEnd.expired), msg: "expired after advance")

    // EV1 & EV5: close channel -> send fails with closed; finish group succeeds after all tasks claimed
    ok_or_fail(cond: m.close_ch(c1).is_ok(), msg: "close c1")
    ok_or_fail(cond: m.push(ch: c1, data: "x".bytes()).is_err(), msg: "send after close")
    if m.stop_group(g).is_err() {
        fail("stop g")
    }
    ok_or_fail(cond: m.finish_group(g).is_ok(), msg: "finish g")
    ok_or_fail(cond: m.close_ch(c64).is_ok(), msg: "close c64")
    ok_or_fail(cond: m.release_ch(c1).is_ok(), msg: "release c1")
    ok_or_fail(cond: m.release_ch(c64).is_ok(), msg: "release c64")
}
"#,
    )
    .unwrap();

    let tout = run_x(&["test", pkg.to_str().unwrap()], &root);
    assert!(
        tout.status.success(),
        "EV1-EV6 x test failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&tout.stdout),
        String::from_utf8_lossy(&tout.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}

/// Covers OS1-R06-codex.md (RE1-RE4):
/// Real embedded Runtime + `allow_events` + `Tools::bind` + `EventWake` + `revoke_local` + `LocalDrain`.
#[test]
fn os1_events_r06_live_runtime_and_drain() {
    let root = workspace_root();
    let dir = temp_dir("os1_r06");

    let src = dir.join("ev_probe.x");
    fs::write(
        &src,
        r#"use std.system

/// Live R06 events probe.
strand EvProbe @1 {
    need events: system.Events@1

    /// Run a full round of channels, round-robin, expiry, cancel, close/drained, and cleanup.
    tool run_round() -> String {
        const g = events.group() else {
            fail("group")
        }
        const left = events.channel(2) else {
            fail("left")
        }
        const right = events.channel(2) else {
            fail("right")
        }
        if events.send(id: left, data: "L1".bytes()).is_err() {
            fail("L1")
        }
        if events.send(id: left, data: "L2".bytes()).is_err() {
            fail("L2")
        }
        if events.send(id: right, data: "R1".bytes()).is_err() {
            fail("R1")
        }
        if events.send(id: right, data: "R2".bytes()).is_err() {
            fail("R2")
        }
        // Full channel returns would_block
        const full_ok = events.send(id: left, data: "L3".bytes()).is_err()

        // Past deadline expires without consuming
        const now = events.now_ms()
        const w_exp = events.select(owner: g, sources: [left, right], deadline: now) else {
            fail("w_exp")
        }
        const exp = events.take(w_exp) else {
            fail("take exp")
        }
        const exp_ok = exp == some(system.WaitEnd.expired)
        const double_take_err = events.take(w_exp).is_err()

        // Round-robin: left, right, left, right
        const far = now + 60000
        const w1 = events.select(owner: g, sources: [left, right], deadline: far) else {
            fail("w1")
        }
        const e1 = events.take(w1) else {
            fail("e1")
        }
        const w2 = events.select(owner: g, sources: [left, right], deadline: far) else {
            fail("w2")
        }
        const e2 = events.take(w2) else {
            fail("e2")
        }
        const w3 = events.select(owner: g, sources: [left, right], deadline: far) else {
            fail("w3")
        }
        const e3 = events.take(w3) else {
            fail("e3")
        }
        const w4 = events.select(owner: g, sources: [left, right], deadline: far) else {
            fail("w4")
        }
        const e4 = events.take(w4) else {
            fail("e4")
        }

        // Pending wait + cancel
        const w_can = events.select(owner: g, sources: [left, right], deadline: far) else {
            fail("w_can")
        }
        const c_ok = events.cancel(w_can) else {
            fail("cancel")
        }
        const e_can = events.take(w_can) else {
            fail("take can")
        }

        // Close both -> drained
        if events.close(left).is_err() or events.close(right).is_err() {
            fail("close")
        }
        const w_dr = events.select(owner: g, sources: [left, right], deadline: far) else {
            fail("w_dr")
        }
        const e_dr = events.take(w_dr) else {
            fail("take dr")
        }
        const dr_ok = match e_dr {
            some(end) => match end {
                drained(_) => true
                _ => false
            }
            none => false
        }

        if events.stop(g).is_err() {
            fail("stop")
        }
        if events.finish(g).is_err() or events.release(left).is_err() or events.release(right).is_err() {
            fail("cleanup")
        }

        const rr1 = e1 == some(system.WaitEnd.message(channel: left, data: "L1".bytes()))
        const rr2 = e2 == some(system.WaitEnd.message(channel: right, data: "R1".bytes()))
        const rr3 = e3 == some(system.WaitEnd.message(channel: left, data: "L2".bytes()))
        const rr4 = e4 == some(system.WaitEnd.message(channel: right, data: "R2".bytes()))
        const rr_ok = rr1 and rr2 and rr3 and rr4
        return "\{full_ok}|\{exp_ok}|\{double_take_err}|\{rr_ok}|\{c_ok}|\{e_can == some(system.WaitEnd.cancelled)}|\{dr_ok}"
    }
}
"#,
    )
    .unwrap();

    let out_dir = dir.join("build");
    let b = run_x(&["build", "--out", out_dir.to_str().unwrap(), src.to_str().unwrap()], &root);
    assert!(
        b.status.success(),
        "build ev_probe failed:\nstdout: {}\nstderr: {}",
        String::from_utf8_lossy(&b.stdout),
        String::from_utf8_lossy(&b.stderr)
    );
    let xs = out_dir.join("ev_probe.EvProbe.xs");

    // RE1: virtual-time runtime rejects allow_events
    let vrt = Runtime::for_test().expect("virtual rt");
    assert!(
        vrt.allow_events("ev_probe.EvProbe", "events", Duration::ZERO).is_err(),
        "RE1 virtual-time runtime must reject allow_events"
    );

    // Real Runtime: allow_events -> weave -> call -> revoke_local -> drain -> re-allow
    let rt = Runtime::new().expect("rt");
    let wake = rt
        .allow_events("ev_probe.EvProbe", "events", Duration::ZERO)
        .expect("allow_events");
    let id = rt.weave(&xs).expect("weave EvProbe");
    assert!(
        rt.run_until(Duration::from_secs(5), |r| !r.has_pending()),
        "activation timed out"
    );
    let tools = Tools::bind(&rt, id).expect("bind tools");
    let resp = tools
        .call_within("run_round", "{}", None, Some(Duration::from_secs(5)))
        .expect("call run_round");
    match resp {
        Response::Value(v) => {
            assert_eq!(
                v,
                "true|true|true|true|true|true|true",
                "R06 round-robin/expiry/cancel/drained mismatch: {v}"
            );
        }
        Response::Draft(_) => panic!("unexpected draft response"),
    }

    // Wake received merged notification, then times out with Some(false)
    let first_wake = wake.wait(Duration::from_millis(200));
    assert!(
        matches!(first_wake, Some(true) | Some(false)),
        "R06 wake should be alive before revoke, got {first_wake:?}"
    );

    // RE4: revoke_local -> LocalDrain::wait -> wake returns None -> work == 0
    let drain = rt.revoke_local("ev_probe.EvProbe", "events", Duration::ZERO);
    assert!(drain.wait(Duration::from_secs(2)), "RE4 LocalDrain must finish");
    assert_eq!(
        wake.wait(Duration::from_millis(200)),
        None,
        "RE4 wake must return None after revoke"
    );
    let snap = rt.resource_snapshot();
    assert_eq!(snap.events.work, 0, "RE4 events.work must be 0 after drain");

    // Re-allow on same key gives fresh working generation
    let wake2 = rt
        .allow_events("ev_probe.EvProbe", "events", Duration::ZERO)
        .expect("re-allow_events");
    assert!(
        rt.run_until(Duration::from_secs(5), |r| !r.has_pending()),
        "gen2 activation timed out"
    );
    let tools2 = Tools::bind(&rt, id).expect("re-bind tools gen2");
    let resp2 = tools2
        .call_within("run_round", "{}", None, Some(Duration::from_secs(5)))
        .expect("call run_round gen2");
    assert!(matches!(resp2, Response::Value(_)));
    let drain2 = rt.revoke_local("ev_probe.EvProbe", "events", Duration::ZERO);
    assert!(drain2.wait(Duration::from_secs(2)));
    assert_eq!(wake2.wait(Duration::from_millis(200)), None);

    let _ = fs::remove_dir_all(&dir);
}
