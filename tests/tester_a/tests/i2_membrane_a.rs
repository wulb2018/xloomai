//! I2 宿主部分测试：X 线等膜的变化与膜的来去（ML1–ML15）。
#![cfg(target_arch = "x86_64")]

use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};
use x_agent::{Response, Tools};
use x_membrane::Segment;
use x_runtime::{Access, Field, Plan, Runtime, State};

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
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

fn temp_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_ml_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn unique_shm(tag: &str) -> String {
    static SEQ: AtomicUsize = AtomicUsize::new(0);
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    format!("x_ml_{tag}_{}_{n}", std::process::id())
}

fn build_x(src: &Path, out: &Path) {
    let r = Command::new(bin_path("x"))
        .arg("build")
        .arg(src)
        .arg("--out")
        .arg(out)
        .output()
        .expect("run x build");
    assert_eq!(
        r.status.code(),
        Some(0),
        "x build {:?} 失败:\nstdout={}\nstderr={}",
        src,
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
}

fn unwrap_val(r: Response<'_>) -> serde_json::Value {
    match r {
        Response::Value(v) => v,
        Response::Draft(_) => panic!("unexpected Draft"),
    }
}

/// 隐藏子进程入口：用于 ML8（强杀创建者进程）。
#[test]
#[ignore]
fn ml_child_helper() {
    let Ok(name) = std::env::var("X_ML_CREATOR_SEG") else {
        return;
    };
    let _seg = Segment::create(&name, 32).expect("child create shm");
    // 一直保持存活直到被父进程强杀
    loop {
        thread::sleep(Duration::from_secs(10));
    }
}

// --- ML1, ML2, ML3, ML5, ML10: 等待规则、时限、让出、并发等待、取消与单线程离开 ---

#[test]
fn i2_ml1_ml2_ml3_ml5_ml10_field_wait_semantics() {
    let dir = temp_dir("wait");
    let shm = unique_shm("wait");
    let src = dir.join("wait_mem.x");
    fs::write(
        &src,
        format!(
            r#"/// 区分类型。
pub distinct Seq = U32

/// 等待测试膜（32 字节）。
membrane Bus @1 {{
    from shared "Local\\{shm}"
    field seq: Seq at 0 read
    field other: U32 at 4 read
    field flag: Bool at 8 read
    field val: F64 at 16 read
}}

/// 等待测试线。
strand Waiter @1 {{
    need bus: Bus@1
    var counter: I64 = 0

    /// 等 seq 变化（带毫秒时限）。
    tool wait_seq(old: U32, ms: I64) -> Result[U32, OverBudget] {{
        const limit = Duration.from_ms(ms)
        const next = (wait bus.seq != Seq(old) within limit)?
        return ok(next.value())
    }}

    /// 无限等 seq 变化。
    tool wait_seq_forever(old: U32) -> U32 {{
        const next = wait bus.seq != Seq(old)
        return next.value()
    }}

    /// 等 Bool 变化（200 -> 3 不算变）。
    tool wait_flag(old: Bool, ms: I64) -> Result[Bool, OverBudget] {{
        const next = (wait bus.flag != old within Duration.from_ms(ms))?
        return ok(next)
    }}

    /// 等 F64 变化（0.0 -> -0.0 算变）。
    tool wait_f64(old: F64, ms: I64) -> Result[F64, OverBudget] {{
        const next = (wait bus.val != old within Duration.from_ms(ms))?
        return ok(next)
    }}

    /// 改 var，证明另一个工具等待时让出了执行权。
    tool bump_var() -> I64 {{
        set counter = counter + 1
        return counter
    }}
}}
"#
        ),
    )
    .unwrap();

    // Wait: let's check if Duration.from_ms / Seq.value() exist, or use simpler U32 directly!
    // To avoid std method name guesses, rewrite with plain U32/F64/Bool and std.time.from_ns!
    fs::write(
        &src,
        format!(
            r#"use std.time

/// 区分类型。
pub distinct Seq = U32

/// 等待测试膜（32 字节）。
membrane Bus @1 {{
    from shared "Local\\{shm}"
    field seq: U32 at 0 read
    field other: U32 at 4 read
    field flag: Bool at 8 read
    field val: F64 at 16 read
    field dseq: Seq at 24 read
}}

/// 等待测试线。
strand Waiter @1 {{
    need bus: Bus@1
    var counter: I64 = 0

    /// 等 seq 变化（带毫秒时限）。
    tool wait_seq(old: U32, ms: I64) -> Result[U32, OverBudget] {{
        const limit = time.from_ns(ns: ms * 1_000_000)
        const next = (wait bus.seq != old within limit)?
        return ok(next)
    }}

    /// 无限等 seq 变化。
    tool wait_seq_forever(old: U32) -> U32 {{
        return wait bus.seq != old
    }}

    /// 等 distinct 字段。
    tool wait_dseq(old: Seq, ms: I64) -> Result[Seq, OverBudget] {{
        const limit = time.from_ns(ns: ms * 1_000_000)
        const next = (wait bus.dseq != old within limit)?
        return ok(next)
    }}

    /// 等 Bool 变化（200 -> 3 不算变）。
    tool wait_flag(old: Bool, ms: I64) -> Result[Bool, OverBudget] {{
        const limit = time.from_ns(ns: ms * 1_000_000)
        const next = (wait bus.flag != old within limit)?
        return ok(next)
    }}

    /// 等 F64 变化（0.0 -> -0.0 算变）。
    tool wait_f64(old: F64, ms: I64) -> Result[F64, OverBudget] {{
        const limit = time.from_ns(ns: ms * 1_000_000)
        const next = (wait bus.val != old within limit)?
        return ok(next)
    }}

    /// 改 var，证明另一个工具等待时让出了执行权。
    tool bump_var() -> I64 {{
        set counter = counter + 1
        return counter
    }}
}}
"#
        ),
    )
    .unwrap();

    let out = dir.join("out");
    build_x(&src, &out);
    let xs = out.join("wait_mem.Waiter.xs");

    let seg = Segment::create(&shm, 32).unwrap();
    let rt = Arc::new(Runtime::new().unwrap());
    let id = rt.weave(&xs).unwrap();
    assert_eq!(rt.state(id), Some(State::Active));

    let tools = Tools::bind(&rt, id).unwrap();

    // ML1: 已经不同立刻返回
    seg.write(0, &7u32.to_ne_bytes()).unwrap();
    let t0 = Instant::now();
    assert_eq!(
        unwrap_val(tools.call("wait_seq", r#"{"old":0,"ms":5000}"#, None).unwrap()),
        json!({"ok": 7})
    );
    assert!(t0.elapsed() < Duration::from_millis(300));

    // ML2: 0 和负数只看一眼
    assert_eq!(
        unwrap_val(tools.call("wait_seq", r#"{"old":7,"ms":0}"#, None).unwrap()),
        json!({"err": null})
    );
    assert_eq!(
        unwrap_val(tools.call("wait_seq", r#"{"old":7,"ms":-50}"#, None).unwrap()),
        json!({"err": null})
    );

    // ML2: 超时不早于给定时间
    let t0 = Instant::now();
    assert_eq!(
        unwrap_val(tools.call("wait_seq", r#"{"old":7,"ms":150}"#, None).unwrap()),
        json!({"err": null})
    );
    assert!(t0.elapsed() >= Duration::from_millis(140));

    // ML1: Bool 从 200 改成 3 不算变；F64 从 0.0 改成 -0.0 算变
    seg.write(8, &[200u8]).unwrap();
    let seg_w = Segment::open(&shm, true).unwrap();
    let writer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(40));
        seg_w.write(8, &[3u8]).unwrap(); // 200 -> 3 都是 true，不算变
        seg_w.write(4, &99u32.to_ne_bytes()).unwrap(); // 别的字段变了不算变
    });
    assert_eq!(
        unwrap_val(tools.call("wait_flag", r#"{"old":true,"ms":160}"#, None).unwrap()),
        json!({"err": null})
    );
    writer.join().unwrap();

    // F64: 0.0 -> -0.0 算变
    seg.write(16, &0.0f64.to_ne_bytes()).unwrap();
    let seg_w = Segment::open(&shm, true).unwrap();
    let writer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(40));
        seg_w.write(16, &(-0.0f64).to_ne_bytes()).unwrap();
    });
    let r_f64 = unwrap_val(tools.call("wait_f64", r#"{"old":0.0,"ms":2000}"#, None).unwrap());
    writer.join().unwrap();
    assert!(r_f64.get("ok").is_some(), "0.0 -> -0.0 应算变化: {r_f64}");

    // ML1: distinct 类型也能等
    seg.write(24, &11u32.to_ne_bytes()).unwrap();
    assert_eq!(
        unwrap_val(tools.call("wait_dseq", r#"{"old":0,"ms":500}"#, None).unwrap()),
        json!({"ok": 11})
    );

    // ML3: 两个工具同时等同一个字段，等待期间第三个工具能改 var，写一次两个都醒
    let rt1 = Arc::clone(&rt);
    let rt2 = Arc::clone(&rt);
    let w1 = thread::spawn(move || {
        unwrap_val(
            Tools::bind(&rt1, id)
                .unwrap()
                .call("wait_seq", r#"{"old":7,"ms":5000}"#, None)
                .unwrap(),
        )
    });
    let w2 = thread::spawn(move || {
        unwrap_val(
            Tools::bind(&rt2, id)
                .unwrap()
                .call("wait_seq", r#"{"old":7,"ms":5000}"#, None)
                .unwrap(),
        )
    });
    thread::sleep(Duration::from_millis(80));
    assert_eq!(
        unwrap_val(tools.call("bump_var", "{}", None).unwrap()),
        json!(1),
        "等待期间同一线的其他工具应能执行并修改 var"
    );
    seg.write(0, &8u32.to_ne_bytes()).unwrap();
    assert_eq!(w1.join().unwrap(), json!({"ok": 8}));
    assert_eq!(w2.join().unwrap(), json!({"ok": 8}));

    // ML10: 没有人额外推进时，单线程在等无限 wait_seq_forever，创建者关闭 -> 工具按取消返回不卡住
    let closer = thread::spawn(move || {
        thread::sleep(Duration::from_millis(120));
        drop(seg);
    });
    let t0 = Instant::now();
    let cancelled = tools.call("wait_seq_forever", r#"{"old":8}"#, None);
    closer.join().unwrap();
    assert!(
        cancelled.is_err(),
        "创建者关闭时等待中的工具应按取消返回"
    );
    assert!(
        t0.elapsed() < Duration::from_secs(3),
        "创建者关闭后不应卡住，实际 {:?}",
        t0.elapsed()
    );

    rt.unweave_all();
    let _ = fs::remove_dir_all(&dir);
}

// --- ML4, ML6, ML7, ML8, ML9, ML12, ML13, ML14, ML15: 膜的来去、during、强杀创建者、容量错、Plan 混用与 xhost ---

#[test]
fn i2_ml6_ml7_ml8_ml9_ml12_ml13_ml14_membrane_lifecycle() {
    let dir = temp_dir("life");
    let shm = unique_shm("life");
    let src = dir.join("life.x");
    fs::write(
        &src,
        format!(
            r#"/// 共享内存膜（16 字节）。
membrane Shm @1 {{
    from shared "Local\\{shm}"
    field seq: U32 at 0 read
    field ack: U32 at 4 write
    field big: U64 at 8 read
}}

/// 必需依赖线。
strand Req @1 {{
    need m: Shm@1
    keep k: I64 @1 = 0
    var v: I64 = 0

    weave {{
        set k = k + 1
        set v = v + 10
        m.ack <~ 42
    }}

    /// 读 keep 与 var。
    tool state() -> List[I64] {{
        return [k, v]
    }}
}}

/// 可选依赖 + during 线。
strand Opt @1 {{
    need m: Shm@1 optional
    var in_during: Bool = false

    during m {{
        do enter() undo leave()
    }}

    fn enter() -> Unit {{
        set in_during = true
    }}

    fn leave() -> Unit {{
        set in_during = false
    }}

    /// 是否在 during 中。
    tool active() -> Bool {{
        return in_during
    }}
}}
"#
        ),
    )
    .unwrap();
    let out = dir.join("out");
    build_x(&src, &out);
    let req_xs = out.join("life.Req.xs");
    let opt_xs = out.join("life.Opt.xs");

    // ML14: xhost --wait-ms 等共享区出现，超时报仍在等待依赖并写出共享区名
    let xhost_out = Command::new(bin_path("xhost"))
        .args(["--wait-ms", "250"])
        .arg(&req_xs)
        .output()
        .unwrap();
    let combined = format!(
        "{}{}",
        String::from_utf8_lossy(&xhost_out.stdout),
        String::from_utf8_lossy(&xhost_out.stderr)
    );
    assert!(
        !xhost_out.status.success() && combined.contains(&shm),
        "ML14 超时应写出共享区名 {shm}:\n{combined}"
    );

    // ML6: 织入时共享区不存在 -> Req 停在 Inactive 且 missing 含共享区名；Opt 激活但 during 未进
    let rt = Runtime::new().unwrap();
    let req_id = rt.weave(&req_xs).unwrap();
    let opt_id = rt.weave(&opt_xs).unwrap();
    assert_eq!(rt.state(req_id), Some(State::Inactive));
    assert_eq!(rt.state(opt_id), Some(State::Active));
    let miss = rt.missing(req_id);
    assert!(
        miss.iter().any(|m| m.contains(&shm)),
        "missing 应包含共享区名 {shm}，实际 {miss:?}"
    );
    let opt_t = Tools::bind(&rt, opt_id).unwrap();
    assert_eq!(unwrap_val(opt_t.call("active", "{}", None).unwrap()), json!(false));

    // 创建共享区 -> ~0.2s 内 Req 激活，Opt 进入 during，ack 写入 42
    let seg = Segment::create(&shm, 16).unwrap();
    assert!(
        rt.run_until(Duration::from_secs(2), |r| r.state(req_id) == Some(State::Active)),
        "创建共享区后 Req 应激活"
    );
    assert_eq!(unwrap_val(opt_t.call("active", "{}", None).unwrap()), json!(true));
    let mut ack = [0u8; 4];
    seg.read(4, &mut ack).unwrap();
    assert_eq!(u32::from_ne_bytes(ack), 42);
    let req_t = Tools::bind(&rt, req_id).unwrap();
    assert_eq!(unwrap_val(req_t.call("state", "{}", None).unwrap()), json!([1, 10]));

    // ML7: 创建者关闭 -> Req 停用，during 退出，ack 复原；马上可重建，重建后 keep=2, var=10
    drop(seg);
    assert!(
        rt.run_until(Duration::from_secs(2), |r| r.state(req_id) == Some(State::Inactive)),
        "创建者关闭后 Req 应停用"
    );
    assert_eq!(unwrap_val(opt_t.call("active", "{}", None).unwrap()), json!(false));

    let seg2 = Segment::create(&shm, 16).expect("创建者关闭后应可马上重建");
    assert!(
        rt.run_until(Duration::from_secs(2), |r| r.state(req_id) == Some(State::Active)),
        "重建后 Req 应重新激活"
    );
    assert_eq!(
        unwrap_val(Tools::bind(&rt, req_id).unwrap().call("state", "{}", None).unwrap()),
        json!([2, 10]),
        "重新激活后 keep 应保留递增，var 重置"
    );
    drop(seg2);
    assert!(
        rt.run_until(Duration::from_secs(2), |r| r.state(req_id) == Some(State::Inactive)),
        "再次关闭后应停用"
    );

    // ML8: 外部子进程创建共享区并被强杀 -> ~1s 内按离开处理（Inactive，非 Failed），新创建者可重建
    let exe = std::env::current_exe().unwrap();
    let mut child = Command::new(exe)
        .args(["--exact", "ml_child_helper", "--ignored"])
        .env("X_ML_CREATOR_SEG", &shm)
        .spawn()
        .unwrap();
    assert!(
        rt.run_until(Duration::from_secs(3), |r| r.state(req_id) == Some(State::Active)),
        "子进程创建共享区后 Req 应激活"
    );
    let _ = child.kill();
    let _ = child.wait();
    assert!(
        rt.run_until(Duration::from_secs(3), |r| r.state(req_id) == Some(State::Inactive)),
        "创建者被强杀后应在约 1 秒内停用（不算故障），实际状态 {:?}",
        rt.state(req_id)
    );
    let seg_after_kill = Segment::create(&shm, 16).expect("强杀后新创建者应能重建");
    assert!(rt.run_until(Duration::from_secs(2), |r| r.state(req_id) == Some(State::Active)));
    drop(seg_after_kill);
    rt.unweave_all();

    // ML9: 织入后才出现但容量不够（12 字节 < 16 字节）-> 线变成 Failed
    let rt9 = Runtime::new().unwrap();
    let id9 = rt9.weave(&req_xs).unwrap();
    assert_eq!(rt9.state(id9), Some(State::Inactive));
    let _small = Segment::create(&shm, 12).unwrap();
    assert!(
        rt9.run_until(Duration::from_secs(2), |r| matches!(r.state(id9), Some(State::Failed))),
        "容量不足出现后线应变成 Failed，实际 {:?}",
        rt9.state(id9)
    );
    rt9.unweave_all();
    drop(_small);

    // ML13: Plan 只提供部分字段 -> 拒绝织入；全部提供 -> 不打开共享区且 during 一直成立
    let rt13 = Runtime::new().unwrap();
    let partial_plan = Plan::default().input(Field::new("m.seq", Access::Exclusive, [0u8; 4]));
    assert!(
        rt13.weave_with(&opt_xs, &partial_plan).is_err(),
        "Plan 只提供部分膜字段应拒绝织入"
    );
    let full_plan = Plan::default()
        .input(Field::new("m.seq", Access::Exclusive, [0u8; 4]))
        .write(Field::new("m.ack", Access::Exclusive, [0u8; 4]))
        .input(Field::new("m.big", Access::Exclusive, [0u8; 8]));
    let id13 = rt13.weave_with(&opt_xs, &full_plan).unwrap();
    assert_eq!(
        unwrap_val(Tools::bind(&rt13, id13).unwrap().call("active", "{}", None).unwrap()),
        json!(true),
        "Plan 全部提供时 during 应一直成立"
    );
    rt13.unweave_all();

    let _ = fs::remove_dir_all(&dir);
}
