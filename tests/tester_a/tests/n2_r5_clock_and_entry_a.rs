//! N2 R5：remote 接口提供方入口限制检查与 std.time 宿主时钟降级/虚拟时钟测试。
#![cfg(target_arch = "x86_64")]

use serde_json::json;
use std::fs;
use std::path::PathBuf;
use std::process::Command;
use x_agent::{Response, Tools};
use x_runtime::{Runtime, State};

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn x_bin() -> PathBuf {
    let exe = format!("x{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_n2_r5_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn find_by_suffix(dir: &std::path::Path, suffix: &str) -> PathBuf {
    for ent in fs::read_dir(dir).unwrap().flatten() {
        let p = ent.path();
        if p.file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| n.ends_with(suffix))
        {
            return p;
        }
    }
    panic!("在 {:?} 中未找到以 {suffix} 结尾的文件", dir);
}

#[test]
fn n2_r5_remote_entry_refinement_and_host_clock() {
    let dir = temp_dir("pkg");
    let src_dir = dir.join("src");
    fs::create_dir_all(&src_dir).unwrap();

    fs::write(dir.join("x.pack"), "pack n2r5 @1.0.0\n").unwrap();

    fs::write(
        src_dir.join("svc.x"),
        r#"use std.time

/// 远程接口。
pub interface Rem @1 remote {
    /// 不等待的远程函数：n 在 1..=5，s 长度 1..=3（按字符计）。
    fn check_sync(n: U8 in 1..=5, s: String len 1..=3) -> I64
    /// 会等待的远程函数。
    fn check_async(n: U8 in 1..=5) -> U8
    /// 由 tool 实现的远程成员（接口限制 1..=10）。
    fn via_tool(n: U8 in 1..=10) -> U8
    /// 读取调用次数，验证越界时函数体未执行。
    fn hits() -> I64
}

/// 非 remote 接口（不检查入口限制）。
pub interface Loc @1 {
    /// 限制 1..=5。
    fn check_local(n: U8 in 1..=5) -> U8
}

/// 提供方线。
strand Prov @1 {
    /// 提供远程接口。
    give rem: Rem@1
    /// 提供本机接口。
    give loc: Loc@1
    var count: I64 = 0

    weave {
        provide rem = self
        provide loc = self
    }

    /// 同步实现。
    fn check_sync(n: U8 in 1..=5, s: String len 1..=3) -> I64 {
        set count = count + 1
        if n == 5 {
            return 100 + s.len()
        }
        return s.len()
    }

    /// 异步实现（含 wait）。
    fn check_async(n: U8 in 1..=5) -> U8 {
        set count = count + 1
        wait(10ms)
        return n * 10
    }

    /// tool 实现接口成员，工具自身限制 3..=20，与接口 1..=10 都要检查。
    tool via_tool(n: U8 in 3..=20) -> U8 {
        set count = count + 1
        return n
    }

    /// 计数。
    fn hits() -> I64 {
        return count
    }

    /// 非 remote 实现。
    fn check_local(n: U8 in 1..=5) -> U8 {
        return n
    }
}

/// 调用方线，把各种调用包成无限制参数工具以便传入越界值。
strand Caller @1 {
    need rem: Rem@1
    need loc: Loc@1

    /// 调用 check_sync。
    tool call_sync(n: U8, s: String) -> I64 {
        return rem.check_sync(n: n, s: s)
    }

    /// 调用 check_async。
    tool call_async(n: U8) -> U8 {
        return rem.check_async(n: n)
    }

    /// 调用 via_tool（通过接口）。
    tool call_via_tool(n: U8) -> U8 {
        return rem.via_tool(n: n)
    }

    /// 读取提供方 hits。
    tool get_hits() -> I64 {
        return rem.hits()
    }

    /// 调用非 remote 接口。
    tool call_local(n: U8) -> U8 {
        return loc.check_local(n: n)
    }
}

/// 时钟测试线。
strand ClockCheck @1 {
    /// 等一小时并测 time.since 与 time.monotonic。
    tool wait_hour() -> Bool {
        const m0 = time.monotonic()
        const wall = time.now()
        wait(1h)
        const elapsed = time.since(t: wall)
        const m1 = time.monotonic()
        return elapsed == 1h and (m1 - m0) == 1h
    }
}
"#,
    )
    .unwrap();

    fs::write(
        src_dir.join("svc_test.x"),
        r#"use std.time

test "virtual clock wait 1h matches time.since" {
    const t0 = time.now()
    const m0 = time.monotonic()
    wait(1h)
    const dt = time.since(t: t0)
    const dm = time.monotonic() - m0
    expect dt == 1h
    expect dm == 1h
}
"#,
    )
    .unwrap();

    // 1. x lower (默认 0.2)：host.now / host.mono，无 @native.time_*_ns
    let out02 = dir.join("out02");
    let r = Command::new(x_bin())
        .arg("lower")
        .arg(&dir)
        .arg("--out")
        .arg(&out02)
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "x lower 0.2 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
    let clock_xir_02 = fs::read_to_string(find_by_suffix(&out02, "ClockCheck.xir")).unwrap();
    assert!(
        clock_xir_02.contains("host.now") && clock_xir_02.contains("host.mono"),
        "xir 0.2 应使用 host.now 和 host.mono:\n{clock_xir_02}"
    );
    assert!(
        !clock_xir_02.contains("@native.time_now_ns")
            && !clock_xir_02.contains("@native.time_mono_ns"),
        "xir 0.2 不应出现 @native.time_*_ns:\n{clock_xir_02}"
    );

    // 2. --xir 0.1 相反
    let out01 = dir.join("out01");
    let r = Command::new(x_bin())
        .arg("lower")
        .arg(&dir)
        .args(["--xir", "0.1", "--out"])
        .arg(&out01)
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "x lower 0.1 失败:\n{}",
        String::from_utf8_lossy(&r.stderr)
    );
    let clock_xir_01 = fs::read_to_string(find_by_suffix(&out01, "ClockCheck.xir")).unwrap();
    assert!(
        clock_xir_01.contains("@native.time_now_ns")
            && clock_xir_01.contains("@native.time_mono_ns"),
        "xir 0.1 应使用 @native.time_*_ns:\n{clock_xir_01}"
    );
    assert!(
        !clock_xir_01.contains("host.now") && !clock_xir_01.contains("host.mono"),
        "xir 0.1 不应出现 host.now / host.mono:\n{clock_xir_01}"
    );

    // 3. x test 验证 wait(1h) 与 time.since
    let r = Command::new(x_bin()).arg("test").arg(&dir).output().unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "x test 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );

    // 4. x build + Runtime 验证提供方入口限制（边界通过、越界失败且函数体不执行、tool 双重限制、非 remote 不检查）
    let out_build = dir.join("build");
    let r = Command::new(x_bin())
        .arg("build")
        .arg(&dir)
        .arg("--out")
        .arg(&out_build)
        .output()
        .unwrap();
    assert_eq!(
        r.status.code(),
        Some(0),
        "x build 失败:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );

    let rt = Runtime::new().unwrap();
    let prov_id = rt.weave(&find_by_suffix(&out_build, "Prov.xs")).unwrap();
    let caller_id = rt.weave(&find_by_suffix(&out_build, "Caller.xs")).unwrap();
    assert_eq!(rt.state(prov_id), Some(State::Active));
    assert_eq!(rt.state(caller_id), Some(State::Active));

    let caller = Tools::bind(&rt, caller_id).unwrap();
    let prov = Tools::bind(&rt, prov_id).unwrap();
    let val = |r: Response<'_>| match r {
        Response::Value(v) => v,
        Response::Draft(_) => panic!("unexpected Draft"),
    };

    // 边界值通过：n=1, s="猫"(1字符3字节); n=5, s="一二三"(3字符9字节)
    assert_eq!(
        val(caller.call("call_sync", r#"{"n":1,"s":"猫"}"#, None).unwrap()),
        json!(3)
    );
    assert_eq!(
        val(caller.call("call_sync", r#"{"n":5,"s":"一二三"}"#, None).unwrap()),
        json!(109)
    );
    assert_eq!(
        val(caller.call("call_async", r#"{"n":5}"#, None).unwrap()),
        json!(50)
    );
    // via_tool 通过接口和工具自身调用：交集 3..=10 通过
    assert_eq!(
        val(caller.call("call_via_tool", r#"{"n":3}"#, None).unwrap()),
        json!(3)
    );
    assert_eq!(
        val(caller.call("call_via_tool", r#"{"n":10}"#, None).unwrap()),
        json!(10)
    );
    assert_eq!(
        val(prov.call("via_tool", r#"{"n":10}"#, None).unwrap()),
        json!(10)
    );
    assert_eq!(
        val(caller.call("get_hits", "{}", None).unwrap()),
        json!(6)
    );

    // 越界调用：全部失败，且 hits 仍为 6（函数体未执行）
    assert!(
        caller.call("call_sync", r#"{"n":0,"s":"a"}"#, None).is_err(),
        "n=0 应被入口拒绝"
    );
    assert!(
        caller.call("call_sync", r#"{"n":6,"s":"a"}"#, None).is_err(),
        "n=6 应被入口拒绝"
    );
    assert!(
        caller.call("call_sync", r#"{"n":1,"s":""}"#, None).is_err(),
        "空串应被入口拒绝"
    );
    assert!(
        caller
            .call("call_sync", r#"{"n":1,"s":"一二三四"}"#, None)
            .is_err(),
        "4 个汉字超过 len 1..=3 应被入口拒绝"
    );
    assert!(
        caller.call("call_async", r#"{"n":0}"#, None).is_err(),
        "会等待的 fn 越界也应被入口拒绝"
    );
    // tool 实现：通过接口调用 n=2 违反工具 3..=20，n=11 违反接口 1..=10
    assert!(
        caller.call("call_via_tool", r#"{"n":2}"#, None).is_err(),
        "n=2 违反工具自身 3..=20 应拒绝"
    );
    assert!(
        caller.call("call_via_tool", r#"{"n":11}"#, None).is_err(),
        "n=11 违反接口 1..=10 应拒绝"
    );
    // 直接作为工具调用 n=11 也应被接口限制拒绝
    assert!(
        prov.call("via_tool", r#"{"n":11}"#, None).is_err(),
        "直接调 tool 时 n=11 违反接口限制应拒绝"
    );

    assert_eq!(
        val(caller.call("get_hits", "{}", None).unwrap()),
        json!(6),
        "越界调用时提供方函数体不得执行"
    );

    // 非 remote 接口按新规则（Q3 types.md 1.3）在范围内可正常调用；
    // 旧的“越界 n=9 应当成功”断言已按 Q3 答疑移除，以便编译器去掉 local_fn 例外。
    assert_eq!(
        val(caller.call("call_local", r#"{"n":3}"#, None).unwrap()),
        json!(3)
    );

    rt.unweave_all();
    let _ = fs::remove_dir_all(&dir);
}
