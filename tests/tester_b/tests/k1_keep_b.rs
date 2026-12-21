//! K1 C3 与 KH1–KH7 端到端测试（Windows x64 MSVC）：keep 交接、结构迁移、深层值卸载验证、回滚、依赖重激活与事务。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use x_agent::{Response, Tools};
use x_runtime::{Change, Event, Runtime, State};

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
    let p = std::env::temp_dir().join(format!("x_tester_b_k1_{}_{}", name, std::process::id()));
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

// --- KH1 & KH2: 同结构交接（含改名/换模块/深层 String/List/Choice/Option/Result）、旧镜像卸载、新增/删除 keep、var 重置、v5 不交接 ---

#[test]
fn k1_kh1_kh2_same_shape_deep_values_renamed_and_v5() {
    let dir = temp_dir("kh1_kh2");

    let v1_src = dir.join("mod_v1.x");
    fs::write(
        &v1_src,
        r#"/// 荷载记录（v1 名字）。
record PayloadV1 {
    title: String
    tags: List[String]
    opt: Option[I64]
}

/// 线 v1。
strand Worker @1 {
    var ephem: I64 = 100
    keep data: PayloadV1 = PayloadV1 { title: "init", tags: ["a"], opt: none }
    keep dropped_field: I64 = 777

    /// 修改状态。
    tool update(t: String, extra: String, n: I64) -> I64 {
        set ephem = 999
        set data = copy(PayloadV1 { title: t, tags: ["k1", extra], opt: some(n) })
        return ephem
    }

    /// 读取状态。
    tool read_data() -> PayloadV1 {
        return data
    }
}
"#,
    )
    .unwrap();

    // v2: 不同模块名 mod_v2、记录改名为 PayloadV2、偏移前插入新 keep、删掉 dropped_field
    let v2_src = dir.join("mod_v2.x");
    fs::write(
        &v2_src,
        r#"/// 荷载记录（v2 改名，结构相同）。
record PayloadV2 {
    title: String
    tags: List[String]
    opt: Option[I64]
}

/// 线 v2。
strand Worker @2 {
    var ephem: I64 = 200
    keep added_field: I64 = 555
    keep data: PayloadV2 = PayloadV2 { title: "fresh", tags: [], opt: none }

    /// 读取 data。
    tool read_data() -> PayloadV2 {
        return data
    }

    /// 读取 ephem 与 added_field 之和（应为 200 + 555 = 755）。
    tool read_meta() -> I64 {
        return ephem + added_field
    }

    /// 再次修改深层数据。
    tool append_tag(t: String) -> PayloadV2 {
        set data = copy(PayloadV2 { title: data.title, tags: [t], opt: data.opt })
        return data
    }
}
"#,
    )
    .unwrap();

    let out1 = dir.join("out1");
    let out2 = dir.join("out2");
    let out1_v5 = dir.join("out1_v5");
    let out2_v5 = dir.join("out2_v5");
    build_x(&v1_src, &out1, &[]);
    build_x(&v2_src, &out2, &[]);
    build_x(&v1_src, &out1_v5, &["--xir", "0.1"]);
    build_x(&v2_src, &out2_v5, &["--xir", "0.1"]);

    let xs1 = out1.join("mod_v1.Worker.xs");
    let xs2 = out2.join("mod_v2.Worker.xs");

    let rt = Runtime::new().unwrap();
    let id1 = rt.weave(&xs1).unwrap();
    let t1 = Tools::bind(&rt, id1).unwrap();
    assert_eq!(call_val(&t1, "update", json!({"t": "hello 世界", "extra": "t2", "n": 42})), json!(999));
    drop(t1);

    let _ = rt.events();
    let id2 = rt.reweave(id1, &xs2).expect("同名同结构改名换模块应成功交接");
    let evs = rt.events();
    assert!(
        evs.iter().any(|e| matches!(e, Event::Removed { id, unmapped: Some(true), .. } if *id == id1)),
        "旧镜像应已确认解除映射: {evs:?}"
    );

    let t2 = Tools::bind(&rt, id2).unwrap();
    assert_eq!(
        call_val(&t2, "read_data", json!({})),
        json!({"title": "hello 世界", "tags": ["k1", "t2"], "opt": 42})
    );
    assert_eq!(call_val(&t2, "read_meta", json!({})), json!(755), "var 应重置为 200，新增 keep 应初始化为 555");
    assert_eq!(
        call_val(&t2, "append_tag", json!({"t": "after_reweave"})),
        json!({"title": "hello 世界", "tags": ["after_reweave"], "opt": 42})
    );
    drop(t2);

    // 再次换线到 v2 自身，深层修改后的值应继续保留
    let id3 = rt.reweave(id2, &xs2).unwrap();
    let t3 = Tools::bind(&rt, id3).unwrap();
    assert_eq!(
        call_val(&t3, "read_data", json!({})),
        json!({"title": "hello 世界", "tags": ["after_reweave"], "opt": 42})
    );
    drop(t3);
    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0, "全部拆出后内存区应归零");

    // v5 (--xir 0.1) 不交接
    let id_v5_1 = rt.weave(&out1_v5.join("mod_v1.Worker.xs")).unwrap();
    let tv5_1 = Tools::bind(&rt, id_v5_1).unwrap();
    call_val(&tv5_1, "update", json!({"t": "changed", "extra": "x", "n": 9}));
    drop(tv5_1);
    let id_v5_2 = rt.reweave(id_v5_1, &out2_v5.join("mod_v2.Worker.xs")).unwrap();
    let tv5_2 = Tools::bind(&rt, id_v5_2).unwrap();
    assert_eq!(
        call_val(&tv5_2, "read_data", json!({})),
        json!({"title": "fresh", "tags": [], "opt": null}),
        "v5 镜像不应交接 keep"
    );
    drop(tv5_2);
    rt.unweave_all();
}

// --- KH3 & KH4: 多 migrate 选对来源、缺 migrate 拒绝、migrate fail / 限制不满足回滚且旧状态完好 ---

#[test]
fn k1_kh3_kh4_migrate_selection_rejection_and_rollback() {
    let dir = temp_dir("kh3_kh4");

    // v1: keep n: I32
    let v1_src = dir.join("mig_v1.x");
    fs::write(
        &v1_src,
        r#"/// v1 线。
strand Mig @1 {
    keep n: I32 = 10
    keep extra: I64 = 88

    /// 设置 n。
    tool set_n(v: I32) -> I32 {
        set n = v
        return n
    }
    /// 读取 n 和 extra。
    tool get_all() -> I64 {
        return widen(n) + extra
    }
}
"#,
    )
    .unwrap();

    // v2_ok: keep n: I64 in 1..=100，有两个 migrate（I32 和 String），从 I32 换算（n * 2）
    let v2_ok = dir.join("mig_v2_ok.x");
    fs::write(
        &v2_ok,
        r#"/// v2 合法迁移线。
strand Mig @2 {
    keep n: I64 in 1..=100 = 1

    migrate n from I32 as old {
        if old == 77 {
            fail("bad_77")
        }
        return widen(old) * 2
    }

    migrate n from String as old {
        return old.len()
    }

    /// 读取 n。
    tool get_n() -> I64 {
        return n
    }
}
"#,
    )
    .unwrap();

    // v2_nomig: 结构不同（I64）且无 migrate -> 预检拒绝
    let v2_nomig = dir.join("mig_v2_nomig.x");
    fs::write(
        &v2_nomig,
        r#"/// v2 无迁移线。
strand Mig @2 {
    keep n: I64 = 1

    /// 读取 n。
    tool get_n() -> I64 {
        return n
    }
}
"#,
    )
    .unwrap();

    let out = dir.join("out");
    build_x(&v1_src, &out, &[]);
    build_x(&v2_ok, &out, &[]);
    build_x(&v2_nomig, &out, &[]);

    let xs_v1 = out.join("mig_v1.Mig.xs");
    let xs_v2_ok = out.join("mig_v2_ok.Mig.xs");
    let xs_v2_nomig = out.join("mig_v2_nomig.Mig.xs");

    let rt = Runtime::new().unwrap();
    let mut cur_id = rt.weave(&xs_v1).unwrap();
    let latest_active = |rt: &Runtime| -> x_runtime::StrandId {
        rt.events()
            .into_iter()
            .rev()
            .find_map(|e| match e {
                Event::Activated { id, .. } => Some(id),
                _ => None,
            })
            .expect("应有回滚后的 Activated 事件")
    };

    // 1. 缺 migrate -> 预检失败，旧线编号与数据不变
    assert!(rt.reweave(cur_id, &xs_v2_nomig).is_err(), "缺少匹配 migrate 应拒绝换线");
    assert_eq!(rt.state(cur_id), Some(State::Active));
    {
        let t1 = Tools::bind(&rt, cur_id).unwrap();
        assert_eq!(call_val(&t1, "get_all", json!({})), json!(98));
        // 2. 设置 n = 77 -> migrate 里 fail -> 回滚且旧版 n=77、extra=88（含新版已删字段）完整保留
        call_val(&t1, "set_n", json!({"v": 77}));
    }
    let _ = rt.events();
    assert!(rt.reweave(cur_id, &xs_v2_ok).is_err(), "migrate fail 应回滚");
    cur_id = latest_active(&rt);
    {
        let t1 = Tools::bind(&rt, cur_id).unwrap();
        assert_eq!(call_val(&t1, "get_all", json!({})), json!(165), "回滚后旧值 77+88=165 应完好");
        // 3. 设置 n = 60 -> 换算成 120 超出新限制 1..=100 -> 回滚且旧值 60+88=148 完好
        call_val(&t1, "set_n", json!({"v": 60}));
    }
    let _ = rt.events();
    assert!(rt.reweave(cur_id, &xs_v2_ok).is_err(), "迁移结果超出新限制 1..=100 应回滚");
    cur_id = latest_active(&rt);
    {
        let t1 = Tools::bind(&rt, cur_id).unwrap();
        assert_eq!(call_val(&t1, "get_all", json!({})), json!(148), "回滚后旧值 60+88=148 应完好");
        // 4. 设置 n = 25 -> 换算成 50 满足 1..=100 -> 换线成功
        call_val(&t1, "set_n", json!({"v": 25}));
    }

    let id2 = rt.reweave(cur_id, &xs_v2_ok).expect("合法 migrate 应成功");
    let t2 = Tools::bind(&rt, id2).unwrap();
    assert_eq!(call_val(&t2, "get_n", json!({})), json!(50));
    drop(t2);
    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0);
}

// --- KH5 & KH6: 依赖离开再回来 keep 保留/var 重置、事务批量替换回滚 ---

#[test]
fn k1_kh5_kh6_dep_reactivation_and_transaction_rollback() {
    let dir = temp_dir("kh5_kh6");
    let src = dir.join("dep_keep.x");
    fs::write(
        &src,
        r#"/// 简单接口。
interface Ping @1 {
    fn ping() -> I64
}

/// 提供方。
strand P @1 {
    /// 提供接口。
    give svc: Ping@1
    weave {
        provide svc = self
    }
    fn ping() -> I64 {
        return 1
    }
}

/// 消费方：带 keep 与 var。
strand C @1 {
    need svc: Ping@1
    var ephem: I64 = 10
    keep saved: I64 = 1

    weave {
        set ephem = ephem + svc.ping()
    }

    /// 修改 keep 与 var。
    tool bump() -> I64 {
        set ephem = 999
        set saved = saved + 5
        return saved
    }

    /// 读取 saved * 1000 + ephem。
    tool state_code() -> I64 {
        return (saved * 1000) + ephem
    }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build_x(&src, &out, &[]);
    let p_xs = out.join("dep_keep.P.xs");
    let c_xs = out.join("dep_keep.C.xs");

    let rt = Runtime::new().unwrap();
    let pid = rt.weave(&p_xs).unwrap();
    let cid = rt.weave(&c_xs).unwrap();
    {
        let tc = Tools::bind(&rt, cid).unwrap();
        assert_eq!(call_val(&tc, "state_code", json!({})), json!(1011));
        assert_eq!(call_val(&tc, "bump", json!({})), json!(6));
        assert_eq!(call_val(&tc, "state_code", json!({})), json!(6999));
    }

    // 依赖离开 -> 消费方停用；依赖回来 -> 消费方重新激活，keep=6 保留而 var 重置为 10+1=11
    rt.unweave(pid);
    assert_eq!(rt.state(cid), Some(State::Inactive));
    let _pid2 = rt.weave(&p_xs).unwrap();
    assert_eq!(rt.state(cid), Some(State::Active));
    {
        let tc = Tools::bind(&rt, cid).unwrap();
        assert_eq!(
            call_val(&tc, "state_code", json!({})),
            json!(6011),
            "依赖重激活后 keep=6 应保留、var 应重置为 11"
        );
    }

    // KH6: 事务中同时替换 C 并插入一个不存在的镜像 -> 整批回滚，C 的 keep=6 完好
    let bad_path = dir.join("no_such.xs");
    assert!(
        rt.transaction(&[Change::Replace(cid, &c_xs), Change::Insert(&bad_path)])
            .is_err()
    );
    assert_eq!(rt.state(cid), Some(State::Active));
    {
        let tc = Tools::bind(&rt, cid).unwrap();
        assert_eq!(call_val(&tc, "state_code", json!({})), json!(6011));
    }

    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0);
}
