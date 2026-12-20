//! W1 WA1–WA11 运行时与代码生成集成测试（Windows x64 MSVC，基于 x build --xir 0.2 / 0.1 与 x_runtime）。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use x_runtime::{Event, Runtime, State};

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn x_bin() -> PathBuf {
    let exe = "x.exe";
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_w1rt_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn build_x(dir: &Path, filename: &str, src: &str, xir_ver: &str) -> PathBuf {
    let file = dir.join(filename);
    fs::write(&file, src).unwrap();
    let out_dir = dir.join(format!("out_{xir_ver}"));
    let mut cmd = Command::new(x_bin());
    if let Ok(profile) = std::env::var("USERPROFILE") {
        let cargo_bin = PathBuf::from(profile).join(".cargo").join("bin");
        let cur = std::env::var("PATH").unwrap_or_default();
        cmd.env("PATH", format!("{};{cur}", cargo_bin.display()));
    }
    let p = cmd
        .args(["build"])
        .arg(&file)
        .args(["--xir", xir_ver, "--out"])
        .arg(&out_dir)
        .output()
        .unwrap();
    assert_eq!(
        p.status.code(),
        Some(0),
        "x build --xir {xir_ver} 失败:\n{}\n{}",
        String::from_utf8_lossy(&p.stdout),
        String::from_utf8_lossy(&p.stderr)
    );
    out_dir
}

fn call_i64(rt: &Runtime, id: u64, tool: &str, arg: Option<i64>) -> Result<i64, String> {
    let args = match arg {
        Some(v) => v.to_le_bytes().to_vec(),
        None => Vec::new(),
    };
    let out = unsafe { rt.invoke_tool_v5(id, tool, args, 8) }?;
    Ok(i64::from_le_bytes(out.bytes()[..8].try_into().unwrap()))
}

// --- WA1: 0.1(v5) 与 0.2(v6) 并存互调，v4 拒绝 0.2 ---

#[test]
fn wa1_v5_and_v6_coexist_and_crosscall_and_v4_rejects_v02() {
    let dir = temp_dir("wa1");
    let src = r#"/// 接口。
interface Adder @1 {
    fn add(n: I64) -> I64
}

/// 提供方。
strand Prov @1 {
    /// 暴露接口。
    give adder: Adder@1
    var total: I64 = 10

    weave {
        provide adder = self
    }

    fn add(n: I64) -> I64 {
        set total = total + n
        return total
    }
}

/// 消费方。
strand Cons @1 {
    need adder: Adder@1

    /// 调用提供方。
    tool run(n: I64) -> I64 {
        return adder.add(n)
    }
}
"#;
    let out_v5 = build_x(&dir, "m.x", src, "0.1");
    let out_v6 = build_x(&dir, "m.x", src, "0.2");

    // v5 提供方 + v6 消费方
    {
        let rt = Runtime::new().unwrap();
        let _p = rt.weave(&out_v5.join("m.Prov.xs")).unwrap();
        let c = rt.weave(&out_v6.join("m.Cons.xs")).unwrap();
        assert_eq!(call_i64(&rt, c, "run", Some(5)).unwrap(), 15);
        rt.unweave_all();
    }
    // v6 提供方 + v5 消费方
    {
        let rt = Runtime::new().unwrap();
        let _p = rt.weave(&out_v6.join("m.Prov.xs")).unwrap();
        let c = rt.weave(&out_v5.join("m.Cons.xs")).unwrap();
        assert_eq!(call_i64(&rt, c, "run", Some(7)).unwrap(), 17);
        rt.unweave_all();
    }

    // v4 拒绝 xir 0.2
    let u02 = x_codegen::read_unit(
        "xir 0.2\nunit \"m.S\"\nstrand \"m.S\" @1 {\n    state size 0 align 1\n    stateless\n    weave @m.S.w frame 4 align 4\n}\nfunc @m.S.w(ptr) -> (i32) step {\nb0(v0: ptr):\n    v1 = iconst.i32 0\n    return v1\n}\n",
    )
    .unwrap();
    assert!(
        x_codegen::build_v4(&u02, &dir.join("bad_v4.xs")).is_err(),
        "ABI v4 应拒绝 xir 0.2"
    );

    let _ = fs::remove_dir_all(&dir);
}

// --- WA3 + WA4: 连续挂起、循环复用等待格、普通等待允许插队 vs hold 保持执行权 ---

#[test]
fn wa3_wa4_wait_yields_turn_while_hold_blocks_second_call_and_loop_wait() {
    let dir = temp_dir("wa3_wa4");
    let src = r#"/// 有状态等待线。
strand Stateful @1 {
    var counter: I64 = 0

    fn sub_wait() -> I64 {
        wait 15ms
        return 1
    }

    /// 循环复用等待格 + 局部子帧。
    tool loop_wait() -> I64 {
        var sum = 0
        for i in 0..3 {
            wait 10ms
            set sum = sum + sub_wait() + i
        }
        return sum
    }

    /// 普通等待：等待期间应交出执行权，允许 fast 进入。
    tool slow_yield() -> I64 {
        wait 150ms
        return counter
    }

    /// hold 等待：等待期间保留执行权，fast 必须等到 hold 结束。
    tool slow_hold() -> I64 {
        hold {
            wait 150ms
            set counter = 42
        }
        return counter
    }

    /// 快速读写工具。
    tool fast_bump() -> I64 {
        set counter = counter + 1
        return counter
    }
}
"#;
    let out = build_x(&dir, "w.x", src, "0.2");
    let rt = Arc::new(Runtime::new().unwrap());
    let id = rt.weave(&out.join("w.Stateful.xs")).unwrap();
    assert_eq!(rt.state(id), Some(State::Active));

    // WA3: 循环复用等待格 + 局部子帧 -> (1+0) + (1+1) + (1+2) = 6
    let t_loop = Instant::now();
    assert_eq!(call_i64(&rt, id, "loop_wait", None).unwrap(), 6);
    assert!(
        t_loop.elapsed() >= Duration::from_millis(40),
        "sleep 不应提前结束: {:?}",
        t_loop.elapsed()
    );

    // WA4a: 普通等待期间允许第二个调用 fast_bump 进入并提前完成
    let rt1 = Arc::clone(&rt);
    let t1 = thread::spawn(move || call_i64(&rt1, id, "slow_yield", None).unwrap());
    thread::sleep(Duration::from_millis(25));
    let t_fast = Instant::now();
    let v_fast = call_i64(&rt, id, "fast_bump", None).unwrap();
    let fast_elapsed = t_fast.elapsed();
    let v_slow = t1.join().unwrap();
    assert_eq!(v_fast, 1);
    assert_eq!(v_slow, 1);
    assert!(
        fast_elapsed < Duration::from_millis(90),
        "普通等待期间 fast_bump 应能立即进入，实际耗时 {:?}",
        fast_elapsed
    );

    // WA4b: hold 期间保留执行权，fast_bump 必须等 hold 结束（看到 counter == 42 -> 43）
    let rt2 = Arc::clone(&rt);
    let t2 = thread::spawn(move || call_i64(&rt2, id, "slow_hold", None).unwrap());
    thread::sleep(Duration::from_millis(25));
    let t_blocked = Instant::now();
    let v_after_hold = call_i64(&rt, id, "fast_bump", None).unwrap();
    let blocked_elapsed = t_blocked.elapsed();
    let v_hold = t2.join().unwrap();
    assert_eq!(v_hold, 42);
    assert_eq!(v_after_hold, 43, "fast_bump 必须在 hold 结束后才进入");
    assert!(
        blocked_elapsed >= Duration::from_millis(90),
        "hold 期间不得插队，实际耗时 {:?}",
        blocked_elapsed
    );

    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0);
    let _ = fs::remove_dir_all(&dir);
}

// --- WA6 + WA7 + WA11: together 快照隔离、stateless 并行、在途等待拆出清理 ---

#[test]
fn wa6_wa7_wa11_together_snapshot_stateless_parallel_and_inflight_unweave() {
    let dir = temp_dir("wa6_7_11");
    let src = r#"/// 有状态快照测试线。
strand Snap @1 {
    var val: I64 = 10

    /// 读快照：分支等待期间外部修改 val，分支应仍看到开始时的 10。
    tool read_snap() -> I64 {
        const r = together {
            a: wait_and_read()
            b: val
        }
        return r.a + r.b
    }

    fn wait_and_read() -> I64 {
        wait 80ms
        return val
    }

    /// 修改字段。
    tool set_val(v: I64) -> I64 {
        set val = v
        return val
    }
}

/// 显式无状态线：支持同线并行调用。
strand Pure @1 {
    /// 休眠后返回参数。
    tool nap(v: I64) -> I64 {
        wait 80ms
        return v
    }

    /// 长时间等待用于测拆出取消。
    tool long_nap() -> I64 {
        wait 3s
        return 1
    }
}
"#;
    let out = build_x(&dir, "p.x", src, "0.2");
    let rt = Arc::new(Runtime::new().unwrap());
    let snap_id = rt.weave(&out.join("p.Snap.xs")).unwrap();
    let pure_id = rt.weave(&out.join("p.Pure.xs")).unwrap();

    // WA6: together 开始时 val=10；等待期间另一线程改为 99；两分支都应读到快照 10 -> 10+10=20
    let rt_s = Arc::clone(&rt);
    let t_snap = thread::spawn(move || call_i64(&rt_s, snap_id, "read_snap", None).unwrap());
    thread::sleep(Duration::from_millis(25));
    assert_eq!(call_i64(&rt, snap_id, "set_val", Some(99)).unwrap(), 99);
    assert_eq!(
        t_snap.join().unwrap(),
        20,
        "together 分支应读到开始时的初始快照 10+10=20"
    );

    // WA7: stateless 线两个 80ms 调用并行执行，总耗时应远小于 160ms
    let t_par = Instant::now();
    let rt_p1 = Arc::clone(&rt);
    let rt_p2 = Arc::clone(&rt);
    let h1 = thread::spawn(move || call_i64(&rt_p1, pure_id, "nap", Some(1)).unwrap());
    let h2 = thread::spawn(move || call_i64(&rt_p2, pure_id, "nap", Some(2)).unwrap());
    assert_eq!(h1.join().unwrap(), 1);
    assert_eq!(h2.join().unwrap(), 2);
    assert!(
        t_par.elapsed() < Duration::from_millis(145),
        "无状态线应允许同线并行，实际耗时 {:?}",
        t_par.elapsed()
    );

    // WA11: 在途长时间等待遇到 unweave -> 取消并退出，最终 Removed 确认 unmapped: Some(true)，内存归零
    let rt_l = Arc::clone(&rt);
    let h_long = thread::spawn(move || call_i64(&rt_l, pure_id, "long_nap", None));
    thread::sleep(Duration::from_millis(30));
    let t_unw = Instant::now();
    rt.unweave_all();
    assert!(
        t_unw.elapsed() < Duration::from_secs(1),
        "拆出在途等待调用不应等到 3s 超时"
    );
    assert!(h_long.join().unwrap().is_err(), "在途等待被拆出应返回错误");
    assert_eq!(rt.live_region_bytes(), 0);
    assert!(rt
        .events()
        .iter()
        .all(|e| !matches!(e, Event::Removed { unmapped: Some(false) | None, .. })));

    let _ = fs::remove_dir_all(&dir);
}
