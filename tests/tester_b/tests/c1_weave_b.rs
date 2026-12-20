//! C1 B3：织入、让出与恢复、依赖、断线隔离。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

mod common;

use common::c1::*;
use x_runtime::{Runtime, State};

const HELLO: &str = include_str!("../../../compiler/codegen/examples/hello.xir");

const NEED: &str = r#"
xir 0.1
unit "demo.Need"

iface "demo.Svc" @1 {
    fn ping() -> "I64"
}

strand "demo.Need" @1 {
    state size 0 align 1
    need svc "demo.Svc" @1
    weave @demo.Need.weave frame 4 align 4
}

func @demo.Need.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}
"#;

const FAIL: &str = r#"
xir 0.1
unit "demo.Fail"

data @why = "c1-b3-fail"

strand "demo.Fail" @1 {
    state size 0 align 1
    weave @demo.Fail.weave frame 4 align 4
}

func @demo.Fail.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = data @why
    v2 = iconst.i64 11
    fail v1, v2
}
"#;

const ZERO: &str = r#"
xir 0.1
unit "demo.Zero"

strand "demo.Zero" @1 {
    state size 8 align 8
    weave @demo.Zero.weave frame 16 align 8
}

func @demo.Zero.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = load.i32 v0, 0
    v2 = host.state
    v3 = load.i64 v2, 0
    v4 = load.i64 v0, 8
    v5 = iadd.s v3, v4
    v6 = iconst.i64 0
    v7 = icmp.eq v5, v6
    brif v7, ok, bad
ok:
    v8 = iconst.i32 0
    return v8
bad:
    v9 = data @why
    v10 = iconst.i64 8
    fail v9, v10
}

data @why = "not-zero"
"#;

#[test]
fn b3_optional_missing_can_activate_required_missing_stays_inactive() {
    let dir = workdir("b3-dep");
    let hello = build_in(&dir, "hello.xs", HELLO);
    let need = build_in(&dir, "need.xs", NEED);
    let rt = Runtime::new().unwrap();

    let h = weave_ok(&rt, &hello);
    assert_active(&rt, h);
    assert!(logs(&rt).iter().any(|m| m.contains("Hello from XIR!")));

    let n = weave_ok(&rt, &need);
    assert_eq!(rt.state(n), Some(State::Inactive), "缺少必需依赖时应保持 Inactive，事件 {:?}", rt.events());

    rt.unweave_all();
    assert!(removed_unmapped(&rt).iter().all(|u| *u == Some(true)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn b3_yield_resume_log_and_unmap() {
    let dir = workdir("b3-yield");
    let hello = build_in(&dir, "hello.xs", HELLO);
    let rt = Runtime::new().unwrap();
    let id = weave_ok(&rt, &hello);
    assert_active(&rt, id);
    let ev = rt.events();
    assert!(ev.iter().any(|e| matches!(e, x_runtime::Event::Iter { .. })));
    assert!(ev.iter().any(|e| matches!(e, x_runtime::Event::Log { msg, .. } if msg == "Hello from XIR!")));
    assert!(ev.iter().any(|e| matches!(e, x_runtime::Event::Activated { .. })));
    rt.unweave(id);
    assert!(removed_unmapped(&rt).contains(&Some(true)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn b3_fail_is_isolated_and_keeps_reason() {
    let dir = workdir("b3-fail");
    let fail = build_in(&dir, "fail.xs", FAIL);
    let hello = build_in(&dir, "hello.xs", HELLO);
    let rt = Runtime::new().unwrap();
    let bad = weave_ok(&rt, &fail);
    assert_eq!(rt.state(bad), Some(State::Failed));
    assert!(faults(&rt).iter().any(|d| d.contains("c1-b3-fail")), "{:?}", rt.events());

    let good = weave_ok(&rt, &hello);
    assert_active(&rt, good);
    rt.unweave_all();
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn b3_activation_frame_and_state_start_zero() {
    let dir = workdir("b3-zero");
    let path = build_in(&dir, "zero.xs", ZERO);
    let rt = Runtime::new().unwrap();
    let id = weave_ok(&rt, &path);
    assert_active(&rt, id);
    rt.unweave_all();
    let _ = std::fs::remove_dir_all(&dir);
}
