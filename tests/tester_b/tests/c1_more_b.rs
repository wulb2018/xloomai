//! C1 B6–B9 补测：提供方断线、嵌套 during、限流、回滚、预算与调用主人回收。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

mod common;

use common::c1::*;
use std::time::Instant;
use x_runtime::{Event, Runtime, State};

const PROVIDER: &str = r#"
xir 0.1
unit "demo.Provider"

iface "demo.Svc" @1 {
    fn ping() -> "I64"
    act bump(n: "I64") -> "I64"
}

data @p.undo = "provider-undo"

strand "demo.Provider" @1 {
    state size 8 align 8
    give svc "demo.Svc" @1
    weave @demo.Provider.weave frame 4 align 4
    tool peek() -> "I64" entry @demo.Provider.peek
}

func @demo.Provider.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = host.owner_strand
    v2 = iconst.i64 32
    v3 = iconst.i64 8
    v4 = host.alloc v1, v2, v3
    v5 = host.state
    store v5, v4, 0
    v6 = func @demo.Provider.ping
    store v6, v4, 8
    v7 = func @demo.Provider.bump
    store v7, v4, 16
    v8 = func @demo.Provider.bump.backward
    store v8, v4, 24
    host.provide svc, v4
    v9 = iconst.i32 0
    return v9
}

func @demo.Provider.peek(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = load.i64 v0, 0
    store v3, v2, 0
    v4 = iconst.i32 0
    return v4
}

func @demo.Provider.ping(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = load.i64 v0, 0
    store v3, v2, 0
    v4 = iconst.i32 0
    return v4
}

func @demo.Provider.bump(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = load.i64 v0, 0
    v4 = load.i64 v1, 0
    v5 = iadd.s v3, v4
    store v5, v0, 0
    store v5, v2, 0
    v6 = iconst.i32 0
    return v6
}

func @demo.Provider.bump.backward(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = load.i64 v0, 0
    v4 = load.i64 v1, 0
    v5 = isub.s v3, v4
    store v5, v0, 0
    v6 = data @p.undo
    v7 = iconst.i64 13
    host.log v6, v7
    v8 = iconst.i32 0
    return v8
}
"#;

const BAD_BACK: &str = r#"
xir 0.1
unit "demo.BadBack"

iface "demo.Svc" @1 {
    fn ping() -> "I64"
    act bump(n: "I64") -> "I64"
}

data @why = "backward-fail"

strand "demo.BadBack" @1 {
    state size 8 align 8
    give svc "demo.Svc" @1
    weave @demo.BadBack.weave frame 4 align 4
}

func @demo.BadBack.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = host.owner_strand
    v2 = iconst.i64 32
    v3 = iconst.i64 8
    v4 = host.alloc v1, v2, v3
    v5 = host.state
    store v5, v4, 0
    v6 = func @demo.BadBack.ping
    store v6, v4, 8
    v7 = func @demo.BadBack.bump
    store v7, v4, 16
    v8 = func @demo.BadBack.bump.backward
    store v8, v4, 24
    host.provide svc, v4
    v9 = iconst.i32 0
    return v9
}

func @demo.BadBack.ping(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = load.i64 v0, 0
    store v3, v2, 0
    v4 = iconst.i32 0
    return v4
}

func @demo.BadBack.bump(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = load.i64 v1, 0
    store v3, v0, 0
    store v3, v2, 0
    v4 = iconst.i32 0
    return v4
}

func @demo.BadBack.bump.backward(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = data @why
    v4 = iconst.i64 13
    fail v3, v4
}
"#;

const CONSUMER: &str = r#"
xir 0.1
unit "demo.Consumer"

iface "demo.Svc" @1 {
    fn ping() -> "I64"
    act bump(n: "I64") -> "I64"
}

data @c.undo = "consumer-undo"

strand "demo.Consumer" @1 {
    state size 0 align 1
    need svc "demo.Svc" @1
    weave @demo.Consumer.weave frame 4 align 4
    tool ask() -> "I64" entry @demo.Consumer.ask
    act svc.bump
}

func @demo.Consumer.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = host.owner_strand
    v2 = iconst.i64 8
    v3 = iconst.i64 8
    v4 = host.alloc v1, v2, v3
    v5 = iconst.i64 3
    store v5, v4, 0
    v6 = host.alloc v1, v2, v3
    v7 = host.act svc.bump, v4, v6
    v8 = iconst.i32 0
    v9 = icmp.ne v7, v8
    brif v9, cancelled, done
done:
    v10 = func @demo.Consumer.note
    host.undo v10, v6
    return v8
cancelled:
    cancel
}

func @demo.Consumer.ask(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = slot 8, 8
    v4 = host.call svc.ping, v3, v2
    v5 = iconst.i32 0
    v6 = icmp.ne v4, v5
    brif v6, cancelled, done
done:
    return v5
cancelled:
    cancel
}

func @demo.Consumer.note(ptr) -> (i32) thunk {
b0(v0: ptr):
    v1 = data @c.undo
    v2 = iconst.i64 13
    host.log v1, v2
    v3 = iconst.i32 0
    return v3
}
"#;

fn peek(rt: &Runtime, id: x_runtime::StrandId) -> i64 {
    let out = unsafe { rt.invoke_tool_v5(id, "peek", Vec::new(), 8) }.unwrap();
    i64::from_le_bytes(out.bytes()[..8].try_into().unwrap())
}

#[test]
fn b6_provider_disconnect_and_failed_backward_still_runs_other_undo() {
    let dir = workdir("b6-disc");
    let provider = build_in(&dir, "provider.xs", PROVIDER);
    let consumer = build_in(&dir, "consumer.xs", CONSUMER);
    let rt = Runtime::new().unwrap();
    let p = weave_ok(&rt, &provider);
    let c = weave_ok(&rt, &consumer);
    assert_active(&rt, c);
    assert_eq!(peek(&rt, p), 3);
    rt.unweave(p);
    assert_eq!(rt.state(c), Some(State::Inactive), "提供方拆出后消费方应失活");
    let ask = unsafe { rt.invoke_tool_v5(c, "ask", Vec::new(), 8) };
    assert!(ask.is_err(), "提供方断线后跨线调用应失败");
    rt.unweave_all();

    let bad = build_in(&dir, "bad.xs", BAD_BACK);
    let rt = Runtime::new().unwrap();
    let _p = weave_ok(&rt, &bad);
    let c = weave_ok(&rt, &consumer);
    assert_active(&rt, c);
    rt.unweave(c);
    let logs = logs(&rt);
    assert!(
        logs.iter().any(|m| m == "consumer-undo"),
        "提供方 backward 失败不能阻断其余撤销：{logs:?}"
    );
    let hello = build_in(&dir, "hello.xs", include_str!("../../../compiler/codegen/examples/hello.xir"));
    let h = weave_ok(&rt, &hello);
    assert_active(&rt, h);
    rt.unweave_all();
    let _ = std::fs::remove_dir_all(&dir);
}

const NOTE_P: &str = r#"
xir 0.1
unit "demo.NoteP"

iface "demo.Note" @1 {
    fn note(text: "String") -> "Unit"
}

strand "demo.NoteP" @1 {
    state size 0 align 1
    give note "demo.Note" @1
    weave @demo.NoteP.weave frame 4 align 4
}

func @demo.NoteP.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = host.owner_strand
    v2 = iconst.i64 16
    v3 = iconst.i64 8
    v4 = host.alloc v1, v2, v3
    v5 = host.state
    store v5, v4, 0
    v6 = func @demo.NoteP.note
    store v6, v4, 8
    host.provide note, v4
    v7 = iconst.i32 0
    return v7
}

func @demo.NoteP.note(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i32 0
    return v3
}
"#;

const METRICS_P: &str = r#"
xir 0.1
unit "demo.MetricsP"

iface "demo.Metrics" @1 {
    fn ping() -> "I64"
}

strand "demo.MetricsP" @1 {
    state size 0 align 1
    give metrics "demo.Metrics" @1
    weave @demo.MetricsP.weave frame 4 align 4
}

func @demo.MetricsP.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = host.owner_strand
    v2 = iconst.i64 16
    v3 = iconst.i64 8
    v4 = host.alloc v1, v2, v3
    v5 = host.state
    store v5, v4, 0
    v6 = func @demo.MetricsP.ping
    store v6, v4, 8
    host.provide metrics, v4
    v7 = iconst.i32 0
    return v7
}

func @demo.MetricsP.ping(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i64 1
    store v3, v2, 0
    v4 = iconst.i32 0
    return v4
}
"#;

const NEST: &str = r#"
xir 0.1
unit "demo.Nest"

iface "demo.Note" @1 {
    fn note(text: "String") -> "Unit"
}

iface "demo.Metrics" @1 {
    fn ping() -> "I64"
}

data @n.outer = "outer-enter"
data @n.inner = "inner-enter"
data @n.outer.undo = "outer-exit"
data @n.inner.undo = "inner-exit"
data @n.yield = "yield-mark"

strand "demo.Nest" @1 {
    state size 0 align 1
    need note "demo.Note" @1 optional
    need metrics "demo.Metrics" @1 optional
    weave @demo.Nest.weave frame 4 align 4
    during note @demo.Nest.during_note frame 8 align 4
    during note metrics @demo.Nest.during_note_metrics frame 8 align 4
}

func @demo.Nest.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}

func @demo.Nest.during_note(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = load.i32 v0, 0
    switch v1, resume, [0: start]
start:
    v2 = data @n.outer
    v3 = iconst.i64 11
    host.log v2, v3
    v4 = iconst.i32 42
    store v4, v0, 4
    v5 = iconst.i32 1
    store v5, v0, 0
    return v5
resume:
    v6 = load.i32 v0, 4
    v7 = iconst.i32 42
    v8 = icmp.eq v6, v7
    brif v8, ok, bad
ok:
    v9 = data @n.yield
    v10 = iconst.i64 10
    host.log v9, v10
    v11 = func @demo.Nest.undo_outer
    v12 = null
    host.undo v11, v12
    v13 = iconst.i32 0
    return v13
bad:
    v14 = data @n.yield
    v15 = iconst.i64 10
    fail v14, v15
}

func @demo.Nest.during_note_metrics(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = data @n.inner
    v2 = iconst.i64 11
    host.log v1, v2
    v3 = func @demo.Nest.undo_inner
    v4 = null
    host.undo v3, v4
    v5 = iconst.i32 0
    return v5
}

func @demo.Nest.undo_outer(ptr) -> (i32) thunk {
b0(v0: ptr):
    v1 = data @n.outer.undo
    v2 = iconst.i64 10
    host.log v1, v2
    v3 = iconst.i32 0
    return v3
}

func @demo.Nest.undo_inner(ptr) -> (i32) thunk {
b0(v0: ptr):
    v1 = data @n.inner.undo
    v2 = iconst.i64 10
    host.log v1, v2
    v3 = iconst.i32 0
    return v3
}
"#;

fn during_paths(rt: &Runtime, entered: bool) -> Vec<Vec<String>> {
    rt.events()
        .into_iter()
        .filter_map(|e| match e {
            Event::During { path, entered: flag, .. } if flag == entered => Some(path),
            _ => None,
        })
        .collect()
}

#[test]
fn b7_nested_during_outer_first_inner_first_exit_and_independent_frames() {
    let dir = workdir("b7-nest");
    let nest = build_in(&dir, "nest.xs", NEST);
    let note = build_in(&dir, "note.xs", NOTE_P);
    let metrics = build_in(&dir, "metrics.xs", METRICS_P);
    let rt = Runtime::new().unwrap();
    let c = weave_ok(&rt, &nest);
    assert_active(&rt, c);
    let n = weave_ok(&rt, &note);
    assert_active(&rt, n);
    assert!(logs(&rt).iter().any(|m| m == "outer-enter"), "{:?}", logs(&rt));
    assert!(logs(&rt).iter().any(|m| m == "yield-mark"), "during 让出后应靠自己的帧恢复：{:?}", logs(&rt));
    assert!(!logs(&rt).iter().any(|m| m == "inner-enter"), "内层依赖未到时不应进入内层");

    let m = weave_ok(&rt, &metrics);
    assert_active(&rt, m);
    let entered = during_paths(&rt, true);
    assert!(entered.iter().any(|p| p == &["note".to_string()]), "{entered:?}");
    assert!(
        entered.iter().any(|p| p == &["note".to_string(), "metrics".to_string()]),
        "{entered:?}"
    );
    let outer_at = entered.iter().position(|p| p == &["note".to_string()]).unwrap();
    let inner_at = entered
        .iter()
        .position(|p| p == &["note".to_string(), "metrics".to_string()])
        .unwrap();
    assert!(outer_at < inner_at, "外层应先进入：{entered:?}");

    rt.unweave(m);
    let exited = during_paths(&rt, false);
    assert!(
        exited.iter().any(|p| p == &["note".to_string(), "metrics".to_string()]),
        "撤走内层依赖应退出内层：{exited:?}"
    );
    assert!(
        !exited.iter().any(|p| p == &["note".to_string()]),
        "只撤内层依赖时外层应保持：{exited:?}"
    );
    assert!(logs(&rt).iter().any(|m| m == "inner-exit"), "{:?}", logs(&rt));
    assert!(!logs(&rt).iter().any(|m| m == "outer-exit"), "内层退出不应撤销外层：{:?}", logs(&rt));

    rt.unweave(n);
    assert!(logs(&rt).iter().any(|m| m == "outer-exit"), "{:?}", logs(&rt));
    rt.unweave_all();
    let _ = std::fs::remove_dir_all(&dir);
}

const MORE: &str = r#"
xir 0.1
unit "demo.More"

data @roll = "rolled"
data @slow = "slow-branch"

strand "demo.More" @1 {
    state size 0 align 1
    weave @demo.More.weave frame 4 align 4
    tool limit() -> "I64" entry @demo.More.limit
    tool rollback() -> "I64" entry @demo.More.rollback
    tool overtime() -> "I64" entry @demo.More.overtime
    tool nested() -> "I64" entry @demo.More.nested
}

func @demo.More.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}

func @demo.More.limit(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = slot 8, 8
    v4 = iconst.i64 2
    v5 = iconst.i64 1
    v6 = func @demo.More.sleep_branch
    v7 = host.together v4, v5, v6, v3
    store v7, v2, 0
    v8 = iconst.i32 0
    return v8
}

func @demo.More.sleep_branch(ptr, i64) -> (i32) branch {
b0(v0: ptr, v1: i64):
    v2 = iconst.i64 40000000
    v3 = host.sleep v2
    v4 = iconst.i32 0
    return v4
}

func @demo.More.rollback(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = slot 8, 8
    v4 = iconst.i64 2
    v5 = iconst.i64 1
    v6 = func @demo.More.roll_branch
    v7 = host.together v4, v5, v6, v3
    store v7, v2, 0
    v8 = iconst.i32 0
    return v8
}

func @demo.More.roll_branch(ptr, i64) -> (i32) branch {
b0(v0: ptr, v1: i64):
    v2 = iconst.i64 0
    v3 = icmp.eq v1, v2
    brif v3, undo, fail
undo:
    v4 = func @demo.More.rolled
    host.undo v4, v0
    v5 = iconst.i32 0
    return v5
fail:
    v6 = iconst.i32 1
    return v6
}

func @demo.More.rolled(ptr) -> (i32) thunk {
b0(v0: ptr):
    v1 = data @roll
    v2 = iconst.i64 6
    host.log v1, v2
    v3 = iconst.i32 0
    return v3
}

func @demo.More.overtime(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i64 -1
    v4 = iconst.i64 1
    v5 = func @demo.More.slow
    v6 = slot 8, 8
    v7 = host.pay v3, v4, v5, v6
    v8 = sext.i64 v7
    store v8, v2, 0
    v9 = iconst.i32 0
    return v9
}

func @demo.More.slow(ptr) -> (i32) thunk {
b0(v0: ptr):
    v1 = iconst.i64 30000000
    v2 = host.sleep v1
    v3 = iconst.i32 0
    return v3
}

func @demo.More.nested(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i64 -1
    v4 = iconst.i64 -1
    v5 = func @demo.More.outer_pay
    v6 = slot 8, 8
    v7 = host.pay v3, v4, v5, v6
    v8 = load.i64 v6, 0
    store v8, v2, 0
    v9 = iconst.i32 0
    return v9
}

func @demo.More.outer_pay(ptr) -> (i32) thunk {
b0(v0: ptr):
    v1 = iconst.i64 -1
    v2 = iconst.i64 1
    v3 = func @demo.More.slow
    v4 = host.pay v1, v2, v3, v0
    v5 = sext.i64 v4
    store v5, v0, 0
    v6 = iconst.i32 0
    return v6
}
"#;

#[test]
fn b8_limit_rollback_overtime_and_nested_budget() {
    let dir = workdir("b8-more");
    let path = build_in(&dir, "more.xs", MORE);
    let rt = Runtime::new().unwrap();
    let id = weave_ok(&rt, &path);
    assert_active(&rt, id);

    let start = Instant::now();
    let out = unsafe { rt.invoke_tool_v5(id, "limit", Vec::new(), 8) }.unwrap();
    let elapsed = start.elapsed();
    assert_eq!(i64::from_le_bytes(out.bytes()[..8].try_into().unwrap()), -1);
    assert!(
        elapsed.as_millis() >= 70,
        "limit 为 1 时两个 40ms 分支应接近串行，实际 {} ms",
        elapsed.as_millis()
    );

    let out = unsafe { rt.invoke_tool_v5(id, "rollback", Vec::new(), 8) }.unwrap();
    assert_eq!(i64::from_le_bytes(out.bytes()[..8].try_into().unwrap()), 1);
    assert!(logs(&rt).iter().any(|m| m == "rolled"), "整组失败应撤销已登记效应：{:?}", logs(&rt));

    let out = unsafe { rt.invoke_tool_v5(id, "overtime", Vec::new(), 8) }.unwrap();
    assert_eq!(
        i64::from_le_bytes(out.bytes()[..8].try_into().unwrap()),
        1,
        "时间预算耗尽时 pay 应返回 1"
    );

    let out = unsafe { rt.invoke_tool_v5(id, "nested", Vec::new(), 8) }.unwrap();
    assert_eq!(
        i64::from_le_bytes(out.bytes()[..8].try_into().unwrap()),
        1,
        "内层时间预算耗尽应把 1 写回外层环境"
    );

    rt.unweave_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn b8_fanout_with_local_offline_services() {
    let dir = workdir("b8-fanout");
    let repo = repo();
    let fanout = repo.join("spec/examples/fanout.x");
    let local = repo.join("compiler/codegen/examples/local/fanout.x");
    let mut units = Vec::new();
    for src in [&fanout, &local] {
        let prog = x_sema::load_program(&[src.to_str().unwrap()]).unwrap();
        assert!(prog.report.diags.is_empty(), "{} {:?}", src.display(), prog.report.diags);
        let lowered = x_lower::lower(&prog);
        assert!(lowered.invalid.is_empty(), "{:?}", lowered.invalid);
        assert!(lowered.diags.is_empty(), "{:?}", lowered.diags);
        units.extend(lowered.units);
    }

    let mut images = Vec::new();
    for unit in &units {
        if unit.library {
            continue;
        }
        let path = dir.join(format!("{}.xs", unit.name));
        x_codegen::build(unit, &path).unwrap_or_else(|e| panic!("生成 {} 失败：{e}", unit.name));
        images.push((unit.name.clone(), path));
    }
    let rt = Runtime::new().unwrap();
    for name in ["fanout.Upper", "fanout.Lower", "fanout.Layers"] {
        let path = images.iter().find(|(n, _)| n == name).unwrap_or_else(|| panic!("缺少 {name}"));
        weave_ok(&rt, &path.1);
    }
    let panel = images.iter().find(|(n, _)| n == "fanout.Panel").expect("Panel");
    let id = weave_ok(&rt, &panel.1);
    assert_active(&rt, id);

    let prompt = "Hello X";
    let args = [
        (prompt.as_ptr() as usize).to_le_bytes(),
        prompt.len().to_le_bytes(),
    ]
    .concat();
    let output = unsafe { rt.invoke_tool_v5(id, "compare", args, 40) }.unwrap();
    assert_eq!(output.bytes()[0], 0, "compare 应成功");
    drop(output);
    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0, "Fanout 拆出后线内存应归零");
    let _ = std::fs::remove_dir_all(&dir);
}

const LOCAL_FAIL: &str = r#"
xir 0.1
unit "demo.LocalFail"

data @why = "local-fail"

strand "demo.LocalFail" @1 {
    state size 0 align 1
    weave @demo.LocalFail.weave frame 4 align 4
    tool go() -> "I64" entry @demo.LocalFail.go
    tool stop() -> "I64" entry @demo.LocalFail.stop
}

func @demo.LocalFail.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}

func @demo.LocalFail.go(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = host.owner_call
    v4 = iconst.i64 64
    v5 = iconst.i64 8
    v6 = host.alloc v3, v4, v5
    call @demo.LocalFail.inner()
    v7 = iconst.i64 1
    store v7, v2, 0
    v8 = iconst.i32 0
    return v8
}

func @demo.LocalFail.inner() -> () {
b0:
    v1 = data @why
    v2 = iconst.i64 10
    fail v1, v2
}

func @demo.LocalFail.stop(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = host.owner_call
    v4 = iconst.i64 64
    v5 = iconst.i64 8
    v6 = host.alloc v3, v4, v5
    cancel
}
"#;

#[test]
fn b9_fail_and_cancel_reclaim_call_owner() {
    let dir = workdir("b9-owner");
    let path = build_in(&dir, "fail.xs", LOCAL_FAIL);
    let hello = build_in(&dir, "hello.xs", include_str!("../../../compiler/codegen/examples/hello.xir"));
    let rt = Runtime::new().unwrap();
    let id = weave_ok(&rt, &path);
    let fail = unsafe { rt.invoke_tool_v5(id, "go", Vec::new(), 8) };
    assert!(fail.is_err());
    assert_eq!(rt.state(id), Some(State::Failed), "local 里 fail 应让这根线断线");
    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0, "断线后调用主人应回收");

    let rt = Runtime::new().unwrap();
    let id = weave_ok(&rt, &path);
    let before = rt.live_region_bytes();
    let cancel = unsafe { rt.invoke_tool_v5(id, "stop", Vec::new(), 8) };
    assert!(cancel.is_err());
    assert_eq!(rt.state(id), Some(State::Active), "cancel 只结束当前调用，线应仍 Active");
    let after = rt.live_region_bytes();
    assert!(
        after <= before,
        "cancel 后调用主人应回收，织入后 {before}，调用后 {after}"
    );
    let h = weave_ok(&rt, &hello);
    assert_active(&rt, h);
    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}
