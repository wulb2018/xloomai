//! I2 宿主部分测试：主控线换掉别的线（RP1–RP14）、重启沿用版本（VS1–VS3）、常驻工具（KT1–KT4）与依赖锁（PL1）。
#![cfg(target_arch = "x86_64")]

use serde_json::json;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use x_agent::{Notice, Resident, Response, Tools};
use x_runtime::{Event, Runtime, State};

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
    let p = std::env::temp_dir().join(format!("x_tester_a_rp_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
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

fn make_worker_pkg(dir: &Path, ver_num: i64, weave_body: &str, extra_need: &str) -> PathBuf {
    let pkg = dir.join(format!("w_src_{ver_num}"));
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack app @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        format!(
            r#"/// 干活接口。
pub interface Worker @1 {{
    /// 返回版本号与累计值。
    fn run(add: I64) -> I64
    /// 读取 var（换线后应重置为 0）。
    fn get_temp() -> I64
}}

/// 辅助接口。
pub interface Extra @1 {{
    /// 占位。
    fn ping() -> I64
}}

/// 持久计数。
record Saved @1 {{
    total: I64
}}

/// 干活线。
strand WorkerStrand @1 {{
    /// 提供工作接口。
    give worker: Worker@1
    {extra_need}
    keep saved: Saved @1 = Saved {{ total: 0 }}
    var temp: I64 = 0

    weave {{
        {weave_body}
        provide worker = self
    }}

    /// 工具：返回版本号与累计值。
    tool run(add: I64) -> I64 {{
        set saved = Saved {{ total: saved.total + add }}
        set temp = temp + 1
        return ({ver_num} * 1000) + saved.total
    }}

    /// 工具：读取 var。
    tool get_temp() -> I64 {{
        return temp
    }}
}}
"#
        ),
    )
    .unwrap();
    let out = dir.join(format!("v{ver_num}"));
    build_x(&pkg, &out);
    out.join("app.WorkerStrand.xs")
}

fn make_main_and_store_pkg(dir: &Path) -> (PathBuf, PathBuf, PathBuf) {
    let pkg = dir.join("main_src");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack app @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use std.upgrade

/// 干活接口。
pub interface Worker @1 {
    /// 返回版本号与累计值。
    fn run(add: I64) -> I64
    /// 读取 var。
    fn get_temp() -> I64
}

/// 存储接口。
pub interface Store @1 {
    /// 读取存储版本。
    fn ver() -> I64
}

/// 存储线。
strand StoreStrand @1 {
    /// 提供存储。
    give store: Store@1
    keep tag: I64 @1 = 10

    weave {
        provide store = self
    }

    fn ver() -> I64 {
        return tag
    }
}

/// 主控线。
strand Main @1 {
    need worker: Worker@1 optional
    need store: Store@1 optional
    var during_enters: I64 = 0
    var during_exits: I64 = 0

    during worker {
        do enter_w() undo leave_w()
    }

    fn enter_w() -> Unit {
        set during_enters = during_enters + 1
    }

    fn leave_w() -> Unit {
        set during_exits = during_exits + 1
    }

    /// 读 during 进出次数。
    tool during_counts() -> List[I64] {
        return [during_enters, during_exits]
    }

    /// 直接在 tool 里换 worker。
    tool upgrade_worker(path: String) -> String uses reweave {
        const r = reweave {
            replace worker with path
        }
        return fmt_res(r: r)
    }

    /// 通过 fn 间接换 worker。
    tool upgrade_via_fn(path: String) -> String uses reweave {
        return fmt_res(r: do_upgrade(path: path))
    }

    fn do_upgrade(path: String) -> Result[Unit, upgrade.Refused] uses reweave {
        return reweave {
            replace worker with path
        }
    }

    /// 同时换 worker 和 store。
    tool upgrade_both(pw: String, ps: String) -> String uses reweave {
        const r = reweave {
            replace worker with pw
            replace store with ps
        }
        return fmt_res(r: r)
    }

    fn fmt_res(r: Result[Unit, upgrade.Refused]) -> String {
        return match r {
            ok(_) => "ok"
            err(failed(reason)) => "failed:\{reason}"
            err(rejected) => "rejected"
            err(denied) => "denied"
            err(missing) => "missing"
            err(busy) => "busy"
            err(bad_image(reason)) => "bad_image:\{reason}"
            err(conflict(reason)) => "conflict:\{reason}"
        }
    }
}
"#,
    )
    .unwrap();
    let out = dir.join("main_out");
    build_x(&pkg, &out);
    (
        out.join("app.Main.xs"),
        out.join("app.StoreStrand.xs"),
        pkg,
    )
}

// --- RP1, RP2, RP3, RP4, RP5, RP6, RP10, RP11 ---

#[test]
fn i2_rp1_to_rp11_manage_replace_rollback_permissions_and_events() {
    let dir = temp_dir("rp_core");
    let updates = dir.join("updates");
    fs::create_dir_all(&updates).unwrap();

    let (main_xs, store_xs, _) = make_main_and_store_pkg(&dir);
    let w1_xs = make_worker_pkg(&updates, 1, "", "");
    let _w2_xs = make_worker_pkg(&updates, 2, "", "");
    let _w_fail_xs = make_worker_pkg(&updates, 3, "fail(\"weave_boom\")", "");
    let _w_slow_xs = make_worker_pkg(&updates, 4, "wait(5s)", "");
    let _w_more_perm_xs = make_worker_pkg(&updates, 5, "", "need ex: Extra@1 optional");

    // 坏镜像文件
    fs::write(updates.join("corrupt.xs"), b"not a pe image").unwrap();

    // 1. RP10: 虚拟时钟运行时一律 denied
    let vrt = Runtime::for_test().unwrap();
    let vw = vrt.weave(&w1_xs).unwrap();
    let vm = vrt.weave(&main_xs).unwrap();
    let vtools = Tools::bind(&vrt, vm).unwrap();
    assert_eq!(
        unwrap_val(
            vtools
                .call("upgrade_worker", r#"{"path":"v2/app.WorkerStrand.xs"}"#, None)
                .unwrap()
        ),
        json!("denied")
    );
    vrt.unweave(vm);
    vrt.unweave(vw);

    // 2. RP4: 默认未放行 -> denied；allow_manage 只对匹配的线/键/目录生效
    let mut rt = Runtime::new().unwrap();
    rt.set_replace_timeout(Duration::from_millis(350));
    let w_id = rt.weave(&w1_xs).unwrap();
    let s_id = rt.weave(&store_xs).unwrap();
    let m_id = rt.weave(&main_xs).unwrap();
    assert_eq!(rt.state(w_id), Some(State::Active));
    assert_eq!(rt.state(s_id), Some(State::Active));
    assert_eq!(rt.state(m_id), Some(State::Active));

    let mtools = Tools::bind(&rt, m_id).unwrap();
    assert_eq!(
        unwrap_val(
            mtools
                .call("upgrade_worker", r#"{"path":"v2/app.WorkerStrand.xs"}"#, None)
                .unwrap()
        ),
        json!("denied")
    );
    // RP11: denied 不产生 Replaced 事件
    assert!(
        !rt.take_events()
            .iter()
            .any(|e| matches!(e, Event::Replaced { .. })),
        "denied 不应产生 Replaced 事件"
    );

    // 配置放行后重新建 Runtime（allow_manage 在织入前设置）
    rt.unweave_all();
    let mut rt = Runtime::new().unwrap();
    rt.allow_manage("app.Main", "worker", &updates).unwrap();
    rt.allow_manage("app.Main", "store", &updates).unwrap();
    rt.set_replace_timeout(Duration::from_millis(350));

    let w_id = rt.weave(&w1_xs).unwrap();
    let _s_id = rt.weave(&store_xs).unwrap();
    let m_id = rt.weave(&main_xs).unwrap();
    let mtools = Tools::bind(&rt, m_id).unwrap();
    let call_w = |rt: &Runtime, wid: x_runtime::StrandId, add: i64| -> serde_json::Value {
        let cur = rt.current(wid).unwrap();
        unwrap_val(
            Tools::bind(rt, cur)
                .unwrap()
                .call("run", &format!(r#"{{"add":{add}}}"#), None)
                .unwrap(),
        )
    };
    let call_temp = |rt: &Runtime, wid: x_runtime::StrandId| -> serde_json::Value {
        let cur = rt.current(wid).unwrap();
        unwrap_val(
            Tools::bind(rt, cur)
                .unwrap()
                .call("get_temp", "{}", None)
                .unwrap(),
        )
    };

    // 路径越界（.. 与绝对路径）-> denied
    assert_eq!(
        unwrap_val(
            mtools
                .call("upgrade_worker", r#"{"path":"../outside.xs"}"#, None)
                .unwrap()
        ),
        json!("denied")
    );

    // RP5: missing 与 bad_image
    assert_eq!(
        unwrap_val(
            mtools
                .call("upgrade_worker", r#"{"path":"no_such.xs"}"#, None)
                .unwrap()
        ),
        json!("missing")
    );
    assert!(
        unwrap_val(
            mtools
                .call("upgrade_worker", r#"{"path":"corrupt.xs"}"#, None)
                .unwrap()
        )
        .as_str()
        .unwrap()
        .starts_with("bad_image:")
    );

    // RP1: 累加 keep 到 7，var temp = 1，换到 v2（通过 tool）-> keep 保留 (2000+7+3=2010)，var 重置，during 进出 +1
    assert_eq!(call_w(&rt, w_id, 7), json!(1007));
    assert_eq!(call_temp(&rt, w_id), json!(1));
    let _ = rt.take_events();
    assert_eq!(
        unwrap_val(
            mtools
                .call("upgrade_worker", r#"{"path":"v2/app.WorkerStrand.xs"}"#, None)
                .unwrap()
        ),
        json!("ok")
    );
    // RP11: 检查 Replaced 事件（SHA-256 非空、无错）
    let evs = rt.take_events();
    let replaced = evs
        .iter()
        .find(|e| matches!(e, Event::Replaced { .. }))
        .expect("成功换线应发出 Replaced 事件");
    if let Event::Replaced { upgrade, error } = replaced {
        assert!(error.is_none());
        assert_eq!(upgrade.members.len(), 1);
        assert_eq!(upgrade.members[0].before.len(), 64);
        assert_eq!(upgrade.members[0].after.len(), 64);
        assert_ne!(upgrade.members[0].before, upgrade.members[0].after);
    }

    assert_eq!(
        call_temp(&rt, w_id),
        json!(0),
        "换线后 var 应重置为 0"
    );
    assert_eq!(
        call_w(&rt, w_id, 3),
        json!(2010),
        "换线后 keep 应保留 (7+3=10) 且版本为 2"
    );
    assert_eq!(
        unwrap_val(mtools.call("during_counts", "{}", None).unwrap()),
        json!([2, 1]),
        "换线期间主控线 during 应退出一次并重新进入一次"
    );

    // RP1: 通过 fn 换回 v1，再连续换 10 次
    assert_eq!(
        unwrap_val(
            mtools
                .call("upgrade_via_fn", r#"{"path":"v1/app.WorkerStrand.xs"}"#, None)
                .unwrap()
        ),
        json!("ok")
    );
    assert_eq!(call_w(&rt, w_id, 1), json!(1011));
    for i in 0..10 {
        let p = if i % 2 == 0 {
            r#"{"path":"v2/app.WorkerStrand.xs"}"#
        } else {
            r#"{"path":"v1/app.WorkerStrand.xs"}"#
        };
        assert_eq!(
            unwrap_val(mtools.call("upgrade_worker", p, None).unwrap()),
            json!("ok"),
            "连续第 {i} 次换线应成功"
        );
    }

    // RP3: 织入体 fail("weave_boom") -> failed 且自动退回旧版本
    let fail_res = unwrap_val(
        mtools
            .call("upgrade_worker", r#"{"path":"v3/app.WorkerStrand.xs"}"#, None)
            .unwrap(),
    );
    let fail_s = fail_res.as_str().unwrap();
    assert!(
        fail_s.starts_with("failed:") && fail_s.contains("weave_boom"),
        "织入失败应返回 failed 并含原因，实际 {fail_s}"
    );
    // 旧版本 (v1) 立刻可用且 keep=11 未丢
    assert_eq!(call_w(&rt, w_id, 1), json!(1012));

    // RP3: 超过时限（350ms）未激活 -> failed 并退回
    let slow_res = unwrap_val(
        mtools
            .call("upgrade_worker", r#"{"path":"v4/app.WorkerStrand.xs"}"#, None)
            .unwrap(),
    );
    assert!(
        slow_res.as_str().unwrap().starts_with("failed:"),
        "超时应退回并返回 failed，实际 {slow_res}"
    );
    assert_eq!(call_w(&rt, w_id, 1), json!(1013));

    // RP2: 两根一起换，store 不存在 -> missing，worker 保持 v1 不变
    assert_eq!(
        unwrap_val(
            mtools
                .call(
                    "upgrade_both",
                    r#"{"pw":"v2/app.WorkerStrand.xs","ps":"no_store.xs"}"#,
                    None,
                )
                .unwrap()
        ),
        json!("missing")
    );
    assert_eq!(call_w(&rt, w_id, 0), json!(1013));

    // RP6: 新增依赖权限变多 -> 无审批回调时返回 rejected
    assert_eq!(
        unwrap_val(
            mtools
                .call("upgrade_worker", r#"{"path":"v5/app.WorkerStrand.xs"}"#, None)
                .unwrap()
        ),
        json!("rejected")
    );

    // RP6: 设置审批回调 -> reject 返回 rejected，approve 后换成 v5
    rt.unweave_all();
    let allow_flag = Arc::new(AtomicUsize::new(0));
    let seen_added = Arc::new(Mutex::new(Vec::<String>::new()));
    let mut rt2 = Runtime::new().unwrap();
    rt2.allow_manage("app.Main", "worker", &updates).unwrap();
    let af = Arc::clone(&allow_flag);
    let sa = Arc::clone(&seen_added);
    rt2.approve_with(move |approval| {
        for m in &approval.upgrade().members {
            sa.lock().unwrap().extend(m.added.clone());
        }
        if af.load(Ordering::SeqCst) == 0 {
            approval.reject();
        } else {
            approval.approve();
        }
    });
    let w2 = rt2.weave(&w1_xs).unwrap();
    let m2 = rt2.weave(&main_xs).unwrap();
    let m2t = Tools::bind(&rt2, m2).unwrap();

    assert_eq!(
        unwrap_val(
            m2t.call("upgrade_worker", r#"{"path":"v5/app.WorkerStrand.xs"}"#, None)
                .unwrap()
        ),
        json!("rejected")
    );
    assert!(!seen_added.lock().unwrap().is_empty(), "应列出新增权限");

    allow_flag.store(1, Ordering::SeqCst);
    assert_eq!(
        unwrap_val(
            m2t.call("upgrade_worker", r#"{"path":"v5/app.WorkerStrand.xs"}"#, None)
                .unwrap()
        ),
        json!("ok")
    );
    assert_eq!(call_w(&rt2, w2, 5), json!(5005));

    rt2.unweave_all();
    let _ = fs::remove_dir_all(&dir);
}

// --- VS1, VS2, VS3: 重启后沿用上次版本 ---

#[test]
fn i2_vs1_to_vs3_remember_versions_and_fallback() {
    let dir = temp_dir("vs");
    let updates = dir.join("updates");
    fs::create_dir_all(&updates).unwrap();
    let vfile = dir.join("versions.txt");

    let (main_xs, _, _) = make_main_and_store_pkg(&dir);
    let w1_xs = make_worker_pkg(&updates, 1, "", "");
    let _w2_xs = make_worker_pkg(&updates, 2, "", "");

    // 第 1 次运行：把 Worker 从 v1 换到 v2，写入 versions.txt
    {
        let mut rt = Runtime::new().unwrap();
        rt.allow_manage("app.Main", "worker", &updates).unwrap();
        rt.remember_versions(&vfile).unwrap();
        let _w = rt.weave(&w1_xs).unwrap();
        let m = rt.weave(&main_xs).unwrap();
        let mt = Tools::bind(&rt, m).unwrap();
        assert_eq!(
            unwrap_val(
                mt.call("upgrade_worker", r#"{"path":"v2/app.WorkerStrand.xs"}"#, None)
                    .unwrap()
            ),
            json!("ok")
        );
        rt.unweave_all();
    }
    assert!(vfile.exists(), "换线成功后应写入 versions 文件");

    // VS1: 重启新 Runtime，weave 启动镜像 w1_xs -> 自动沿用 v2，Resumed.error 为 None
    {
        let mut rt = Runtime::new().unwrap();
        rt.allow_manage("app.Main", "worker", &updates).unwrap();
        rt.remember_versions(&vfile).unwrap();
        let w = rt.weave(&w1_xs).unwrap();
        let m = rt.weave(&main_xs).unwrap();
        let evs = rt.take_events();
        assert!(
            evs.iter()
                .any(|e| matches!(e, Event::Resumed { error: None, .. })),
            "重启沿用应发出 error: None 的 Resumed 事件: {evs:?}"
        );
        let wt = Tools::bind(&rt, rt.current(w).unwrap()).unwrap();
        assert_eq!(
            unwrap_val(wt.call("run", r#"{"add":1}"#, None).unwrap()),
            json!(2001),
            "重启后应运行 v2"
        );
        let mt = Tools::bind(&rt, m).unwrap();
        // 换回启动镜像 v1 后，该记录消失
        assert_eq!(
            unwrap_val(
                mt.call("upgrade_worker", r#"{"path":"v1/app.WorkerStrand.xs"}"#, None)
                    .unwrap()
            ),
            json!("ok")
        );
        rt.unweave_all();
    }

    // VS2: 记下的镜像不在放行目录 -> 回退启动镜像，Resumed 写明原因
    {
        let mut rt = Runtime::new().unwrap();
        rt.allow_manage("app.Main", "worker", &updates).unwrap();
        rt.remember_versions(&vfile).unwrap();
        let _w = rt.weave(&w1_xs).unwrap();
        let m = rt.weave(&main_xs).unwrap();
        let mt = Tools::bind(&rt, m).unwrap();
        assert_eq!(
            unwrap_val(
                mt.call("upgrade_worker", r#"{"path":"v2/app.WorkerStrand.xs"}"#, None)
                    .unwrap()
            ),
            json!("ok")
        );
        rt.unweave_all();
    }
    {
        let mut rt = Runtime::new().unwrap();
        // 故意不放行 updates 目录
        rt.remember_versions(&vfile).unwrap();
        let w = rt.weave(&w1_xs).unwrap();
        let _m = rt.weave(&main_xs).unwrap();
        let evs = rt.take_events();
        assert!(
            evs.iter()
                .any(|e| matches!(e, Event::Resumed { error: Some(_), .. })),
            "未放行目录应回退启动镜像并在 Resumed 写明原因: {evs:?}"
        );
        let wt = Tools::bind(&rt, rt.current(w).unwrap()).unwrap();
        assert_eq!(
            unwrap_val(wt.call("run", r#"{"add":1}"#, None).unwrap()),
            json!(1001)
        );
        rt.unweave_all();
    }

    // VS3: 内容损坏的 versions 文件 -> remember_versions 拒绝启动并写明行号
    let bad_file = dir.join("bad_versions.txt");
    fs::write(&bad_file, "garbage line without tabs\n").unwrap();
    let mut rt_bad = Runtime::new().unwrap();
    let err = rt_bad.remember_versions(&bad_file).unwrap_err();
    assert!(
        err.contains('1'),
        "损坏文件错误应写明第 1 行，实际: {err}"
    );

    let _ = fs::remove_dir_all(&dir);
}

// --- KT1–KT4: 常驻工具（重启、返回、拆出、退避） ---

#[test]
fn i2_kt1_to_kt4_resident_tool_lifecycle() {
    let dir = temp_dir("kt");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack kt @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"/// 常驻测试线。
strand Loop @1 {
    keep runs: I64 @1 = 0

    /// 一直运行直到被取消。
    tool spin() -> I64 {
        set runs = runs + 1
        while true {
            wait(20ms)
        }
        return runs
    }

    /// 立刻返回。
    tool quick(x: I64) -> I64 {
        return x + 1
    }

    /// 读取启动次数。
    tool count() -> I64 {
        return runs
    }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build_x(&pkg, &out);
    let xs = out.join("kt.Loop.xs");

    // 1. KT1: 换线 5 次，常驻工具每次被 Interrupted 后自动重启，runs 递增
    let rt = Arc::new(Runtime::new().unwrap());
    let id = rt.weave(&xs).unwrap();
    let notices = Arc::new(Mutex::new(Vec::<Notice>::new()));
    let n_cb = Arc::clone(&notices);
    let res = Resident::start(Arc::clone(&rt), id, "spin".into(), "{}".into(), move |n| {
        n_cb.lock().unwrap().push(n);
    })
    .unwrap();

    // 等第一次 spin 启动
    for _ in 0..40 {
        let cur = rt.current(id).unwrap();
        if unwrap_val(Tools::bind(&rt, cur).unwrap().call("count", "{}", None).unwrap())
            .as_i64()
            .unwrap()
            >= 1
        {
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }

    let mut cur = id;
    for _ in 0..5 {
        cur = rt.reweave(cur, &xs).unwrap();
        std::thread::sleep(Duration::from_millis(60));
    }
    let runs = unwrap_val(Tools::bind(&rt, cur).unwrap().call("count", "{}", None).unwrap())
        .as_i64()
        .unwrap();
    assert!(runs >= 3, "换线后常驻工具应自动重启，runs={runs}");
    assert!(
        notices
            .lock()
            .unwrap()
            .iter()
            .any(|n| matches!(n, Notice::Interrupted)),
        "换线应触发 Notice::Interrupted"
    );

    // KT2/KT4: 拆出后报告 Gone 并迅速结束
    let t0 = Instant::now();
    rt.unweave(cur);
    while !res.finished() && t0.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(res.finished(), "拆出线后常驻工具应在 2 秒内结束");
    drop(res);
    assert!(
        notices
            .lock()
            .unwrap()
            .iter()
            .any(|n| matches!(n, Notice::Gone))
    );

    // 2. KT2: 自己返回 -> Notice::Returned 并结束
    let id2 = rt.weave(&xs).unwrap();
    let n2 = Arc::new(Mutex::new(Vec::<Notice>::new()));
    let n2_cb = Arc::clone(&n2);
    let res2 = Resident::start(
        Arc::clone(&rt),
        id2,
        "quick".into(),
        r#"{"x":41}"#.into(),
        move |n| n2_cb.lock().unwrap().push(n),
    )
    .unwrap();
    let t0 = Instant::now();
    while !res2.finished() && t0.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(res2.finished());
    assert_eq!(*n2.lock().unwrap(), vec![Notice::Returned(json!(42))]);
    drop(res2);

    // 3. KT3: 线没停而工具参数出错 -> 100ms, 200ms 退避重试
    let n3 = Arc::new(Mutex::new(Vec::<Duration>::new()));
    let n3_cb = Arc::clone(&n3);
    let res3 = Resident::start(
        Arc::clone(&rt),
        id2,
        "quick".into(),
        "{}".into(), // 缺必需参数 x
        move |n| {
            if let Notice::Failed(_, d) = n {
                n3_cb.lock().unwrap().push(d);
            }
        },
    )
    .unwrap();
    let t0 = Instant::now();
    while n3.lock().unwrap().len() < 3 && t0.elapsed() < Duration::from_secs(3) {
        std::thread::sleep(Duration::from_millis(20));
    }
    res3.stop();
    rt.unweave(id2);
    drop(res3);
    let pauses = n3.lock().unwrap().clone();
    assert!(pauses.len() >= 3, "应至少退避 3 次: {pauses:?}");
    assert_eq!(pauses[0], Duration::from_millis(100));
    assert_eq!(pauses[1], Duration::from_millis(200));
    assert_eq!(pauses[2], Duration::from_millis(400));

    let _ = fs::remove_dir_all(&dir);
}

// --- PL1: 多个 x build 同时编译同一个包全部成功 ---

#[test]
fn i2_pl1_concurrent_x_build_same_package() {
    let dir = temp_dir("pl1");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack pl1demo @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        "/// 测试线。\nstrand Demo @1 {\n    /// 工具。\n    tool ok_val() -> I64 {\n        return 1\n    }\n}\n",
    )
    .unwrap();

    let x = bin_path("x");
    let mut children = Vec::new();
    for i in 0..3 {
        let out = dir.join(format!("out_{i}"));
        let child = Command::new(&x)
            .arg("build")
            .arg(&pkg)
            .arg("--out")
            .arg(&out)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .expect("spawn x build");
        children.push((i, child));
    }
    for (i, child) in children {
        let out = child.wait_with_output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(0),
            "并发 x build #{i} 应全部成功:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    let _ = fs::remove_dir_all(&dir);
}
