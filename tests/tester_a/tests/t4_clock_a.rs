//! T4 TC1–TC5 Windows x64 MSVC 宿主时钟与虚拟时间调度测试。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use x_agent::{Response, Tools};
use x_membrane::Segment;
use x_runtime::{Event, Runtime, State};

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn bin_path(name: &str) -> PathBuf {
    let exe = format!("{name}.exe");
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_t4_clock_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn build_x(src: &Path, out: &Path, extra: &[&str]) {
    let x = bin_path("x");
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let res = Command::new(&x)
        .arg("build")
        .arg(src)
        .arg("--out")
        .arg(out)
        .args(extra)
        .output()
        .expect("run x build");
    assert_eq!(
        res.status.code(),
        Some(0),
        "x build {:?} 失败:\nstdout={}\nstderr={}",
        src,
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
}

fn call_val(tools: &Tools<'_>, name: &str, v: Value) -> Value {
    let s = serde_json::to_string(&v).unwrap();
    match tools
        .call(name, &s, None)
        .unwrap_or_else(|e| panic!("{name}({s}) 失败: {e}"))
    {
        Response::Value(out) => out,
        Response::Draft(_) => panic!("expected Value"),
    }
}

// --- TC1 & TC2: 系统宿主真实时钟 + 两个独立 Runtime::for_test() 虚拟时钟（1h 瞬间推进且互不干扰） ---

#[test]
fn t4_tc1_tc2_system_clock_and_isolated_virtual_clocks() {
    let dir = temp_dir("tc1_tc2");
    let src = dir.join("clk.x");
    fs::write(
        &src,
        r#"use std.time

/// 时钟测试线。
strand Clk @1 {
    /// 读取 Unix 纳秒。
    tool now_ns() -> I64 {
        return time.now().unix_ns
    }
    /// 读取单调纳秒。
    tool mono_ns() -> I64 {
        return time.to_ns(time.monotonic())
    }
    /// 等待 1 小时后返回当前 Unix 纳秒。
    tool wait_1h() -> I64 {
        wait 1h
        return time.now().unix_ns
    }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build_x(&src, &out, &[]);
    let xs = out.join("clk.Clk.xs");

    // TC1: 系统宿主 Unix 纳秒在前后采样范围内，单调读数不递减
    let sys_rt = Runtime::new().unwrap();
    let sid = sys_rt.weave(&xs).unwrap();
    let stools = Tools::bind(&sys_rt, sid).unwrap();
    let before = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as i64;
    let got_now = call_val(&stools, "now_ns", json!({})).as_i64().unwrap();
    let after = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as i64;
    assert!(got_now >= before - 50_000_000 && got_now <= after + 50_000_000, "now_ns 应在采样范围内");
    let m1 = call_val(&stools, "mono_ns", json!({})).as_i64().unwrap();
    let m2 = call_val(&stools, "mono_ns", json!({})).as_i64().unwrap();
    assert!(m2 >= m1);
    drop(stools);
    sys_rt.unweave_all();

    // TC2: 同进程两个 Runtime::for_test() 独立从 946684800000000000 与 mono 0 起步
    const EPOCH_2000: i64 = 946_684_800_000_000_000;
    const ONE_HOUR_NS: i64 = 3_600_000_000_000;

    let rt_a = Runtime::for_test().unwrap();
    let rt_b = Runtime::for_test().unwrap();
    let ida = rt_a.weave(&xs).unwrap();
    let idb = rt_b.weave(&xs).unwrap();
    let ta = Tools::bind(&rt_a, ida).unwrap();
    let tb = Tools::bind(&rt_b, idb).unwrap();

    assert_eq!(call_val(&ta, "now_ns", json!({})), json!(EPOCH_2000));
    assert_eq!(call_val(&ta, "mono_ns", json!({})), json!(0));
    assert_eq!(call_val(&tb, "now_ns", json!({})), json!(EPOCH_2000));
    assert_eq!(call_val(&tb, "mono_ns", json!({})), json!(0));

    // A 等待 1h，A 前进 1h，B 保持不变
    assert_eq!(call_val(&ta, "wait_1h", json!({})), json!(EPOCH_2000 + ONE_HOUR_NS));
    assert_eq!(call_val(&ta, "mono_ns", json!({})), json!(ONE_HOUR_NS));
    assert_eq!(call_val(&tb, "now_ns", json!({})), json!(EPOCH_2000));
    assert_eq!(call_val(&tb, "mono_ns", json!({})), json!(0));

    drop(ta);
    drop(tb);
    rt_a.unweave_all();
    rt_b.unweave_all();

    // 重新创建从头开始
    let rt_c = Runtime::for_test().unwrap();
    let idc = rt_c.weave(&xs).unwrap();
    let tc = Tools::bind(&rt_c, idc).unwrap();
    assert_eq!(call_val(&tc, "now_ns", json!({})), json!(EPOCH_2000));
    assert_eq!(call_val(&tc, "mono_ns", json!({})), json!(0));
    drop(tc);
    rt_c.unweave_all();
}

// --- TC3: runtime/host/demo/clock.x 并发提醒按最早期限唤醒，总计只过 1h ---

#[test]
fn t4_tc3_concurrent_reminders_virtual_time() {
    let dir = temp_dir("tc3");
    let clock_src = workspace_root().join("runtime").join("host").join("demo").join("clock.x");
    let out = dir.join("out");
    build_x(&clock_src, &out, &[]);
    let xs = out.join("clock.Reminder.xs");

    let rt = Runtime::for_test().unwrap();
    let id = rt.weave(&xs).unwrap();
    assert!(rt.run_until(Duration::from_secs(5), |r| r.state(id) == Some(State::Active)));

    let tools = Tools::bind(&rt, id).unwrap();
    // 2000-01-01T00:00:00Z = 946684800000 ms，经过 1h = +3600000 ms
    let now_ms = call_val(&tools, "now", json!({})).as_i64().unwrap();
    assert_eq!(now_ms, 946_684_800_000 + 3_600_000, "两个并发等待(15min, 1h)合计只应推进 1h");

    let evs = rt.events();
    let has_log = evs.iter().any(|e| match e {
        Event::Log { msg, .. } => msg.contains("900000000000") && msg.contains("3600000000000"),
        _ => false,
    });
    assert!(has_log, "应记录 15min 与 1h 纳秒日志: {evs:?}");

    drop(tools);
    rt.unweave_all();
}

// --- TC4: 虚拟时钟下的 within 预算超时与草稿过期 ---

#[test]
fn t4_tc4_virtual_clock_budget_and_draft_expiry() {
    let dir = temp_dir("tc4");
    let src = dir.join("vbudget.x");
    fs::write(
        &src,
        r#"use std.time

/// 慢服务接口。
interface Slow @1 {
    fn work(d: Duration) -> I64 uses pay
}

/// 慢服务提供方。
strand SlowSvc @1 {
    /// 提供服务。
    give svc: Slow@1
    weave {
        provide svc = self
    }
    fn work(d: Duration) -> I64 uses pay {
        wait d
        return 42
    }
}

/// 预算与草稿测试线。
strand Caller @1 {
    need svc: Slow@1

    /// within 小于等待时间 -> OverBudget。
    tool run_short() -> Result[I64, OverBudget] uses pay {
        return pay svc.work(d: 10s) within 2s
    }

    /// within 大于等待时间 -> 成功，时间只推进 3s。
    tool run_ok() -> Result[I64, OverBudget] uses pay {
        return pay svc.work(d: 3s) within 10s
    }

    /// 预览工具，用于测草稿按虚拟时钟过期。
    tool prev() -> Preview[I64] {
        draft {
            return 7
        }
        apply(v) {
            log("\{v}")
        }
    }

    /// 推进虚拟时钟。
    tool sleep_5s() -> I64 {
        wait 5s
        return time.to_ns(time.monotonic())
    }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build_x(&src, &out, &[]);

    let rt = Runtime::for_test().unwrap();
    let _s = rt.weave(&out.join("vbudget.SlowSvc.xs")).unwrap();
    let c = rt.weave(&out.join("vbudget.Caller.xs")).unwrap();
    let tools = Tools::bind(&rt, c).unwrap();

    // within 2s < 10s -> OverBudget
    assert_eq!(call_val(&tools, "run_short", json!({})), json!({"err": null}));
    // within 10s > 3s -> ok(42)
    assert_eq!(call_val(&tools, "run_ok", json!({})), json!({"ok": 42}));

    // 草稿设置 2s 过期，推进虚拟时钟 5s 后应失效
    let d = match tools.call("prev", "{}", Some(Duration::from_secs(2))).unwrap() {
        Response::Draft(d) => d,
        Response::Value(_) => panic!("expected Draft"),
    };
    assert!(d.valid());
    let _ = call_val(&tools, "sleep_5s", json!({}));
    assert!(!d.valid(), "推进虚拟时钟超过 TTL 后草稿应失效");
    assert!(d.permit().is_err());

    drop(tools);
    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0);
}

// --- TC5: 虚拟宿主拒绝 v5 镜像和未绑定的外部膜（报 offline），系统宿主仍可用 ---

#[test]
fn t4_tc5_virtual_host_rejects_v5_and_external_membrane() {
    let dir = temp_dir("tc5");
    let shm = format!("x_tc5_{}", std::process::id());
    let src = dir.join("mem.x");
    fs::write(
        &src,
        format!(
            r#"/// 膜。
membrane M @1 {{
    from shared "Local\\{shm}"
    field x: U8 at 0 write
}}
/// 使用膜的线。
strand S @1 {{
    need m: M@1
    weave {{
        m.x <~ 1
    }}
}}
"#
        ),
    )
    .unwrap();
    let out_v6 = dir.join("v6");
    let out_v5 = dir.join("v5");
    build_x(&src, &out_v6, &[]);
    build_x(&src, &out_v5, &["--xir", "0.1"]);

    let _seg = Segment::create(&shm, 8).unwrap();

    let vrt = Runtime::for_test().unwrap();
    assert!(vrt.weave(&out_v5.join("mem.S.xs")).is_err(), "虚拟宿主应拒绝 v5 镜像");
    let err_mem = vrt.weave(&out_v6.join("mem.S.xs")).unwrap_err();
    assert!(err_mem.to_lowercase().contains("offline"), "虚拟宿主拒绝外部膜应报 offline，实际: {err_mem}");

    // 系统宿主正常织入与解除映射
    let srt = Runtime::new().unwrap();
    let sid = srt.weave(&out_v6.join("mem.S.xs")).unwrap();
    let _ = srt.events();
    srt.unweave(sid);
    let evs = srt.events();
    assert!(
        evs.iter().any(|e| matches!(e, Event::Removed { id, unmapped: Some(true), .. } if *id == sid)),
        "系统宿主拆出应确认解除映射: {evs:?}"
    );
}
