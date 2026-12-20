//! C1 B6–B9：跨线调用、during / 静止点、together / pay、故障隔离。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

mod common;

use common::c1::*;
use std::sync::Arc;
use std::thread;
use std::time::Duration;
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
    v6 = host.owner_strand
    v7 = data @p.undo
    v8 = iconst.i64 13
    host.log v7, v8
    v9 = iconst.i32 0
    return v9
}
"#;

const PROVIDER_WIDE: &str = r#"
xir 0.1
unit "demo.Wide"

iface "demo.Svc" @1 {
    fn ping() -> "I64"
    act bump(n: "I64") -> "I64"
    fn extra() -> "I64"
}

strand "demo.Wide" @1 {
    state size 8 align 8
    give svc "demo.Svc" @1
    weave @demo.Wide.weave frame 4 align 4
}

func @demo.Wide.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = host.owner_strand
    v2 = iconst.i64 40
    v3 = iconst.i64 8
    v4 = host.alloc v1, v2, v3
    v5 = host.state
    store v5, v4, 0
    v6 = func @demo.Wide.ping
    store v6, v4, 8
    v7 = func @demo.Wide.bump
    store v7, v4, 16
    v8 = func @demo.Wide.bump.backward
    store v8, v4, 24
    v9 = func @demo.Wide.extra
    store v9, v4, 32
    host.provide svc, v4
    v10 = iconst.i32 0
    return v10
}

func @demo.Wide.ping(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i64 9
    store v3, v2, 0
    v4 = iconst.i32 0
    return v4
}

func @demo.Wide.bump(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i64 1
    store v3, v2, 0
    v4 = iconst.i32 0
    return v4
}

func @demo.Wide.bump.backward(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i32 0
    return v3
}

func @demo.Wide.extra(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i64 2
    store v3, v2, 0
    v4 = iconst.i32 0
    return v4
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

const SLEEP_PROVIDER: &str = r#"
xir 0.1
unit "demo.Slow"

iface "demo.Svc" @1 {
    fn ping() -> "I64"
    act bump(n: "I64") -> "I64"
}

strand "demo.Slow" @1 {
    state size 8 align 8
    give svc "demo.Svc" @1
    weave @demo.Slow.weave frame 4 align 4
}

func @demo.Slow.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = host.owner_strand
    v2 = iconst.i64 32
    v3 = iconst.i64 8
    v4 = host.alloc v1, v2, v3
    v5 = host.state
    store v5, v4, 0
    v6 = func @demo.Slow.ping
    store v6, v4, 8
    v7 = func @demo.Slow.bump
    store v7, v4, 16
    v8 = func @demo.Slow.bump.backward
    store v8, v4, 24
    host.provide svc, v4
    v9 = iconst.i32 0
    return v9
}

func @demo.Slow.ping(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i64 30000000
    v4 = host.sleep v3
    v5 = load.i64 v0, 0
    v6 = iconst.i64 1
    v7 = iadd.s v5, v6
    store v7, v0, 0
    store v7, v2, 0
    v8 = iconst.i32 0
    return v8
}

func @demo.Slow.bump(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i64 0
    store v3, v2, 0
    v4 = iconst.i32 0
    return v4
}

func @demo.Slow.bump.backward(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i32 0
    return v3
}
"#;

fn ping(rt: &Runtime, id: x_runtime::StrandId) -> i64 {
    let out = unsafe { rt.invoke_tool_v5(id, "ask", Vec::new(), 8) }.unwrap();
    i64::from_le_bytes(out.bytes()[..8].try_into().unwrap())
}

#[test]
fn b6_late_provider_prefix_queue_and_undo() {
    let dir = workdir("b6");
    let provider = build_in(&dir, "provider.xs", PROVIDER);
    let wide = build_in(&dir, "wide.xs", PROVIDER_WIDE);
    let consumer = build_in(&dir, "consumer.xs", CONSUMER);
    let slow = build_in(&dir, "slow.xs", SLEEP_PROVIDER);

    let rt = Runtime::new().unwrap();
    let c = weave_ok(&rt, &consumer);
    assert_eq!(rt.state(c), Some(State::Inactive), "提供方晚到时消费方应等待");
    let p = weave_ok(&rt, &provider);
    assert_active(&rt, p);
    assert_active(&rt, c);
    assert_eq!(ping(&rt, c), 3, "织入时 bump(3) 后 ping 应读到 3");

    rt.unweave_all();
    let logs = logs(&rt);
    let consumer_undo = logs.iter().position(|m| m == "consumer-undo");
    let provider_undo = logs.iter().position(|m| m == "provider-undo");
    assert!(consumer_undo.is_some(), "拆出时应执行消费方自己的 undo：{logs:?}");
    assert!(provider_undo.is_some(), "拆出时应执行 act 的 backward：{logs:?}");
    assert!(
        consumer_undo < provider_undo,
        "一起拆出时应按登记的逆序撤销：{logs:?}"
    );

    let rt = Runtime::new().unwrap();
    let w = weave_ok(&rt, &wide);
    let c = weave_ok(&rt, &consumer);
    assert_active(&rt, w);
    assert_active(&rt, c);
    assert_eq!(ping(&rt, c), 9, "提供方接口尾部多出的成员不应妨碍前缀匹配");
    rt.unweave_all();

    let rt = Arc::new(Runtime::new().unwrap());
    let _p = weave_ok(&rt, &slow);
    let c = weave_ok(&rt, &consumer);
    assert_active(&rt, c);
    let rt1 = rt.clone();
    let rt2 = rt.clone();
    let t1 = thread::spawn(move || ping(&rt1, c));
    thread::sleep(Duration::from_millis(5));
    let t2 = thread::spawn(move || ping(&rt2, c));
    let a = t1.join().unwrap();
    let b = t2.join().unwrap();
    let mut got = [a, b];
    got.sort();
    assert_eq!(got, [1, 2], "同一提供方的调用应排队串行，状态依次加一：{a} {b}");
    rt.unweave_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn b6_caller_retire_and_provider_fail_do_not_block_other_undo() {
    let dir = workdir("b6-fail");
    let provider = build_in(&dir, "provider.xs", PROVIDER);
    let consumer = build_in(&dir, "consumer.xs", CONSUMER);
    let rt = Runtime::new().unwrap();
    let p = weave_ok(&rt, &provider);
    let c = weave_ok(&rt, &consumer);
    assert_active(&rt, c);
    rt.unweave(c);
    assert!(rt.state(c).is_none() || rt.state(c) == Some(State::Inactive) || matches!(rt.state(c), None));
    assert_active(&rt, p);
    let peeked = unsafe { rt.invoke_tool_v5(p, "peek", Vec::new(), 8) }.unwrap();
    assert_eq!(
        i64::from_le_bytes(peeked.bytes()[..8].try_into().unwrap()),
        0,
        "调用方退役后 bump 应已撤销，参数应保留到 backward"
    );
    rt.unweave(p);
    let hello = build_in(&dir, "hello.xs", include_str!("../../../compiler/codegen/examples/hello.xir"));
    let h = weave_ok(&rt, &hello);
    assert_active(&rt, h);
    rt.unweave_all();
    let _ = std::fs::remove_dir_all(&dir);
}

const OPT_PROVIDER: &str = r#"
xir 0.1
unit "demo.OptP"

iface "demo.Note" @1 {
    fn note(text: "String") -> "Unit"
}

strand "demo.OptP" @1 {
    state size 0 align 1
    give note "demo.Note" @1
    weave @demo.OptP.weave frame 4 align 4
}

func @demo.OptP.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = host.owner_strand
    v2 = iconst.i64 16
    v3 = iconst.i64 8
    v4 = host.alloc v1, v2, v3
    v5 = host.state
    store v5, v4, 0
    v6 = func @demo.OptP.note
    store v6, v4, 8
    host.provide note, v4
    v7 = iconst.i32 0
    return v7
}

func @demo.OptP.note(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = load.ptr v1, 0
    v4 = load.i64 v1, 8
    host.log v3, v4
    v5 = iconst.i32 0
    return v5
}
"#;

const DURING: &str = r#"
xir 0.1
unit "demo.During"

iface "demo.Note" @1 {
    fn note(text: "String") -> "Unit"
}

data @d.enter = "during-enter"
data @d.inner = "during-inner"
data @d.quiet = "after-quiet"
data @d.comp = "quiet-comp"

strand "demo.During" @1 {
    state size 0 align 1
    need note "demo.Note" @1 optional
    weave @demo.During.weave frame 4 align 4
    during note @demo.During.during_note frame 4 align 4
    tool arm() -> "I64" entry @demo.During.arm
}

func @demo.During.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}

func @demo.During.during_note(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = data @d.enter
    v2 = iconst.i64 12
    host.log v1, v2
    v3 = iconst.i32 0
    return v3
}

func @demo.During.arm(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = host.owner_strand
    v4 = iconst.i64 8
    v5 = iconst.i64 8
    v6 = host.alloc v3, v4, v5
    v7 = func @demo.During.quiet
    host.after_quiet v7, v6
    v8 = iconst.i64 1
    store v8, v2, 0
    v9 = iconst.i32 0
    return v9
}

func @demo.During.quiet(ptr) -> (i32) thunk {
b0(v0: ptr):
    v1 = data @d.quiet
    v2 = iconst.i64 11
    host.log v1, v2
    v3 = func @demo.During.comp
    host.undo v3, v0
    v4 = iconst.i32 0
    return v4
}

func @demo.During.comp(ptr) -> (i32) thunk {
b0(v0: ptr):
    v1 = data @d.comp
    v2 = iconst.i64 10
    host.log v1, v2
    v3 = iconst.i32 0
    return v3
}
"#;

#[test]
fn b7_during_enters_when_optional_arrives_and_quiet_runs_compensation() {
    let dir = workdir("b7");
    let consumer = build_in(&dir, "during.xs", DURING);
    let provider = build_in(&dir, "opt.xs", OPT_PROVIDER);
    let rt = Runtime::new().unwrap();
    let c = weave_ok(&rt, &consumer);
    assert_active(&rt, c);
    assert!(!logs(&rt).iter().any(|m| m == "during-enter"), "可选依赖未到时不应进入 during");

    let p = weave_ok(&rt, &provider);
    assert_active(&rt, p);
    assert!(logs(&rt).iter().any(|m| m == "during-enter"), "{:?}", logs(&rt));
    assert!(
        rt.events().iter().any(|e| matches!(e, Event::During { entered: true, .. })),
        "{:?}",
        rt.events()
    );
    let armed = unsafe { rt.invoke_tool_v5(c, "arm", Vec::new(), 8) }.unwrap();
    assert_eq!(i64::from_le_bytes(armed.bytes()[..8].try_into().unwrap()), 1);
    assert!(
        !logs(&rt).iter().any(|m| m == "after-quiet"),
        "工具返回后、settle 之前 after_quiet 不可提前触发：{:?}",
        logs(&rt)
    );
    rt.settle();
    assert!(logs(&rt).iter().any(|m| m == "after-quiet"), "静止后应触发 after_quiet：{:?}", logs(&rt));

    rt.unweave(p);
    assert!(
        rt.events().iter().any(|e| matches!(e, Event::During { entered: false, .. })),
        "依赖撤走应退出 during：{:?}",
        rt.events()
    );
    rt.unweave_all();
    let done = logs(&rt);
    let quiet = done.iter().rposition(|m| m == "after-quiet");
    let comp = done.iter().rposition(|m| m == "quiet-comp");
    assert!(quiet.is_some() && comp.is_some(), "触发后拆出应执行补偿：{done:?}");
    assert!(comp > quiet, "补偿应在 after_quiet 登记之后、拆出时执行：{done:?}");

    let rt = Runtime::new().unwrap();
    let c = weave_ok(&rt, &consumer);
    let _p = weave_ok(&rt, &provider);
    let _ = unsafe { rt.invoke_tool_v5(c, "arm", Vec::new(), 8) }.unwrap();
    rt.unweave_all();
    let dropped = logs(&rt);
    assert!(
        !dropped.iter().any(|m| m == "quiet-comp"),
        "未触发即拆出不应执行补偿：{dropped:?}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

const TOGETHER: &str = r#"
xir 0.1
unit "demo.Together"

strand "demo.Together" @1 {
    state size 0 align 1
    weave @demo.Together.weave frame 4 align 4
    tool run() -> "I64" entry @demo.Together.run
    tool boom() -> "I64" entry @demo.Together.boom
    tool budget() -> "I64" entry @demo.Together.budget
}

func @demo.Together.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}

func @demo.Together.run(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = slot 16, 8
    v4 = iconst.i64 2
    v5 = iconst.i64 1
    v6 = func @demo.Together.branch
    v7 = host.together v4, v5, v6, v3
    v8 = iconst.i64 -1
    v9 = icmp.eq v7, v8
    brif v9, ok, bad
ok:
    v10 = load.i64 v3, 0
    v11 = load.i64 v3, 8
    v12 = iadd.s v10, v11
    store v12, v2, 0
    v13 = iconst.i32 0
    return v13
bad:
    v14 = iconst.i64 -2
    store v14, v2, 0
    v15 = iconst.i32 0
    return v15
}

func @demo.Together.branch(ptr, i64) -> (i32) branch {
b0(v0: ptr, v1: i64):
    v2 = iconst.i64 8
    v3 = imul v1, v2
    v4 = padd v0, v3
    v5 = iconst.i64 10
    v6 = iadd.s v1, v5
    store v6, v4, 0
    v7 = iconst.i32 0
    return v7
}

func @demo.Together.boom(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = slot 16, 8
    v4 = iconst.i64 2
    v5 = iconst.i64 0
    v6 = func @demo.Together.fail_branch
    v7 = host.together v4, v5, v6, v3
    store v7, v2, 0
    v8 = iconst.i32 0
    return v8
}

func @demo.Together.fail_branch(ptr, i64) -> (i32) branch {
b0(v0: ptr, v1: i64):
    v2 = iconst.i64 0
    v3 = icmp.eq v1, v2
    brif v3, fail, ok
fail:
    v4 = iconst.i32 1
    return v4
ok:
    v5 = iconst.i32 0
    return v5
}

func @demo.Together.budget(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = iconst.i64 0
    v4 = iconst.i64 -1
    v5 = func @demo.Together.paid
    v6 = slot 8, 8
    v7 = host.pay v3, v4, v5, v6
    v8 = sext.i64 v7
    store v8, v2, 0
    v9 = iconst.i32 0
    return v9
}

func @demo.Together.paid(ptr) -> (i32) thunk {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}
"#;

#[test]
fn b8_together_values_limit_error_and_pay_budget() {
    let dir = workdir("b8");
    let path = build_in(&dir, "together.xs", TOGETHER);
    let rt = Runtime::new().unwrap();
    let id = weave_ok(&rt, &path);
    assert_active(&rt, id);

    let out = unsafe { rt.invoke_tool_v5(id, "run", Vec::new(), 8) }.unwrap();
    assert_eq!(i64::from_le_bytes(out.bytes()[..8].try_into().unwrap()), 21);

    let out = unsafe { rt.invoke_tool_v5(id, "boom", Vec::new(), 8) }.unwrap();
    assert_eq!(i64::from_le_bytes(out.bytes()[..8].try_into().unwrap()), 0, "分支 0 用 ? 传出错误时 together 应返回 0");

    let out = unsafe { rt.invoke_tool_v5(id, "budget", Vec::new(), 8) }.unwrap();
    let pay = i64::from_le_bytes(out.bytes()[..8].try_into().unwrap());
    assert!(pay == 0 || pay == 1, "预算为 0 时 pay 应完成或报超出预算，实际 {pay}");

    rt.unweave_all();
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
    tool report() -> "I64" entry @demo.LocalFail.report
}

func @demo.LocalFail.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}

func @demo.LocalFail.go(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    call @demo.LocalFail.inner()
    v3 = iconst.i64 1
    store v3, v2, 0
    v4 = iconst.i32 0
    return v4
}

func @demo.LocalFail.inner() -> () {
b0:
    v1 = data @why
    v2 = iconst.i64 10
    fail v1, v2
}

func @demo.LocalFail.stop(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    cancel
}

func @demo.LocalFail.report(ptr, ptr, ptr) -> (i32) entry {
b0(v0: ptr, v1: ptr, v2: ptr):
    v3 = data @why
    v4 = iconst.i64 10
    host.report v3, v4
    cancel
}
"#;

#[test]
fn b9_fail_cancel_report_and_unrelated_image_still_weaves() {
    let dir = workdir("b9");
    let path = build_in(&dir, "fail.xs", LOCAL_FAIL);
    let hello = build_in(&dir, "hello.xs", include_str!("../../../compiler/codegen/examples/hello.xir"));
    let rt = Runtime::new().unwrap();
    let id = weave_ok(&rt, &path);
    assert_active(&rt, id);

    let fail = unsafe { rt.invoke_tool_v5(id, "go", Vec::new(), 8) };
    assert!(fail.is_err(), "local 里 fail 应让工具调用失败");
    assert!(
        faults(&rt).iter().any(|d| d.contains("local-fail")) || fail.as_ref().err().unwrap().contains("local-fail") || rt.state(id) == Some(State::Failed),
        "fail 应留下原因：{:?} {:?}",
        fail.err(),
        rt.events()
    );

    let rt2 = Runtime::new().unwrap();
    let id2 = weave_ok(&rt2, &path);
    let cancel = unsafe { rt2.invoke_tool_v5(id2, "stop", Vec::new(), 8) };
    assert!(cancel.is_err(), "cancel 应结束当前工具调用");
    assert_eq!(rt2.state(id2), Some(State::Active), "cancel 只结束当前调用，线应仍 Active");

    let report = unsafe { rt2.invoke_tool_v5(id2, "report", Vec::new(), 8) };
    assert!(report.is_err());
    let err = report.err().unwrap();
    assert!(err.contains("local-fail") || logs(&rt2).iter().any(|m| m.contains("local-fail")) || faults(&rt2).iter().any(|d| d.contains("local-fail")), "{err} {:?}", rt2.events());

    let h = weave_ok(&rt2, &hello);
    assert_active(&rt2, h);
    rt.unweave_all();
    rt2.unweave_all();
    let _ = std::fs::remove_dir_all(&dir);
}
