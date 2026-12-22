//! I2 RS1–RS9 运行时自换线测试（Windows 与 Linux x86_64 均运行）。
#![cfg(target_arch = "x86_64")]

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use x_agent::{Response, Tools};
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

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_b_i2_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn build_x(src: &Path, out: &Path) {
    let res = Command::new(bin_path("x"))
        .args(["build"])
        .arg(src)
        .args(["--out"])
        .arg(out)
        .output()
        .expect("run x build");
    assert_eq!(
        res.status.code(),
        Some(0),
        "x build {:?} 失败:\n{}\n{}",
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

#[test]
fn i2_rs1_rs2_rs3_rs4_rs8_self_reweave_lifecycle() {
    let dir = temp_dir("rs_all");
    let allow_dir = dir.join("releases");
    fs::create_dir_all(&allow_dir).unwrap();

    // 构建 v1、v2（正常，主版本 @2，var 初值不同）、v_fail（weave fail）、v_wait_fail（wait 后 fail）、v_conflict（keep 变 String 且无 migrate）
    let write_and_build = |sub: &str, src_text: &str| -> PathBuf {
        let src_dir = dir.join(format!("src_{sub}"));
        fs::create_dir_all(&src_dir).unwrap();
        let src_file = src_dir.join("upgrade.x");
        fs::write(&src_file, src_text).unwrap();
        let out = allow_dir.join(sub);
        build_x(&src_file, &out);
        out.join("upgrade.Counter.xs")
    };

    let v1_xs = write_and_build(
        "v1",
        r#"use std.upgrade
/// 计数器 v1。
strand Counter @1 {
    var ephem: I64 = 10
    keep n: I64 = 0

    weave {
        const reason = upgrade.last_failure() else {
            return
        }
        log("v1 failed: \{reason}")
    }

    /// 加一。
    tool bump() -> I64 {
        set n = n + 1
        set ephem = 999
        return n
    }

    /// 读 ephem。
    tool get_ephem() -> I64 {
        return ephem
    }

    /// 换线。
    tool upgrade_to(path: String) -> Result[Unit, upgrade.Refused] uses reweave {
        reweave {
            replace self with path
        }?
        return ok(())
    }

    /// 登记两次（第二次应返回 busy，第一次仍生效）。
    tool upgrade_twice(path: String) -> Result[Unit, upgrade.Refused] uses reweave {
        reweave {
            replace self with path
        }?
        return reweave {
            replace self with path
        }
    }

    /// 登记后在 trial 内失败（请求应作废）。
    tool upgrade_cancelled_trial(path: String) -> I64 uses reweave {
        trial {
            const reg_res = reweave {
                replace self with path
            }
            log("\{reg_res}")
            require false
        } otherwise {
            return 1
        }
        return 0
    }

    /// 读上次失败原因。
    tool last_reason() -> Option[String] {
        return upgrade.last_failure()
    }
}
"#,
    );

    let v2_xs = write_and_build(
        "v2",
        r#"use std.upgrade
/// 计数器 v2（主版本 @2，bump 每次加 10）。
strand Counter @2 {
    var ephem: I64 = 20
    keep n: I64 = 0

    /// 加十。
    tool bump() -> I64 {
        set n = n + 10
        return n
    }

    /// 读 ephem。
    tool get_ephem() -> I64 {
        return ephem
    }

    /// 换线。
    tool upgrade_to(path: String) -> Result[Unit, upgrade.Refused] uses reweave {
        reweave {
            replace self with path
        }?
        return ok(())
    }

    /// 读上次失败原因。
    tool last_reason() -> Option[String] {
        return upgrade.last_failure()
    }
}
"#,
    );

    let _v_fail = write_and_build(
        "v_fail",
        r#"/// 织入体 fail 的坏版本。
strand Counter @2 {
    keep n: I64 = 0
    weave {
        fail("bad-v-fail")
    }
    /// 读。
    tool bump() -> I64 {
        return n
    }
}
"#,
    );

    let _v_wait_fail = write_and_build(
        "v_wait_fail",
        r#"/// 先 wait 再 fail 的坏版本。
strand Counter @2 {
    keep n: I64 = 0
    weave {
        wait 20ms
        fail("bad-after-wait")
    }
    /// 读。
    tool bump() -> I64 {
        return n
    }
}
"#,
    );

    let _v_conflict = write_and_build(
        "v_conflict",
        r#"/// keep 结构冲突且无 migrate。
strand Counter @2 {
    keep n: String = ""
    /// 读。
    tool bump() -> I64 {
        return 0
    }
}
"#,
    );

    // 放一个截断坏镜像与一个目录用于 RS3
    fs::write(allow_dir.join("trunc.xs"), b"MZ\x90").unwrap();
    fs::create_dir_all(allow_dir.join("subdir")).unwrap();

    // RS8: 虚拟宿主调用 allow_reweave 报错；不存在目录报错；织入后才放行报错
    let mut vrt = Runtime::for_test().unwrap();
    assert!(vrt.allow_reweave(&allow_dir).is_err(), "RS8: 虚拟宿主不应允许放行换线目录");

    let mut rt_bad = Runtime::new().unwrap();
    assert!(rt_bad.allow_reweave(&dir.join("no_such_dir")).is_err(), "RS8: 不存在目录应报错");
    let _tmp_id = rt_bad.weave(&v1_xs).unwrap();
    assert!(rt_bad.allow_reweave(&allow_dir).is_err(), "RS8: 织入后才放行应报错");
    rt_bad.unweave_all();

    // 正常宿主放行 allow_dir
    let mut rt = Runtime::new().unwrap();
    rt.allow_reweave(&allow_dir).unwrap();
    let id1 = rt.weave(&v1_xs).unwrap();

    // 先 bump 两次 -> n = 2
    {
        let t1 = Tools::bind(&rt, id1).unwrap();
        // RS8: 工具说明 effects 含 reweave，可正常列出和调用
        assert!(t1.document().to_string().contains("\"reweave\""));
        assert_eq!(call_val(&t1, "bump", json!({})), json!(1));
        assert_eq!(call_val(&t1, "bump", json!({})), json!(2));
        assert_eq!(call_val(&t1, "last_reason", json!({})), json!(null));

        // RS3: 各类拒绝（denied / missing / bad_image / conflict）
        for bad_path in ["", "../escape.xs", "v2\\upgrade.Counter.xs", "/abs/path.xs"] {
            let r = call_val(&t1, "upgrade_to", json!({"path": bad_path}));
            assert_eq!(r, json!({"err": "denied"}), "RS3 {bad_path:?} 应为 denied");
        }
        for miss_path in ["no_such.xs", "subdir"] {
            let r = call_val(&t1, "upgrade_to", json!({"path": miss_path}));
            assert_eq!(r, json!({"err": "missing"}), "RS3 {miss_path:?} 应为 missing");
        }
        let r_bad = call_val(&t1, "upgrade_to", json!({"path": "trunc.xs"}));
        assert!(r_bad["err"].get("bad_image").is_some(), "RS3 trunc.xs 应为 bad_image: {r_bad}");
        let r_conf = call_val(&t1, "upgrade_to", json!({"path": "v_conflict/upgrade.Counter.xs"}));
        assert!(r_conf["err"].get("conflict").is_some(), "RS3 keep 冲突应为 conflict: {r_conf}");

        // RS4: trial 失败作废登记，不换线
        assert_eq!(
            call_val(&t1, "upgrade_cancelled_trial", json!({"path": "v2/upgrade.Counter.xs"})),
            json!(1)
        );
    }
    rt.run_until(Duration::from_secs(2), |r| !r.has_pending());
    assert_eq!(rt.current(id1), Some(id1), "RS4: trial 失败后不应换线");

    // RS2: 换到 v_fail（织入体 fail）-> 退回旧版本，keep=2 保留，last_reason 有值
    {
        let t1 = Tools::bind(&rt, id1).unwrap();
        assert_eq!(
            call_val(&t1, "upgrade_to", json!({"path": "v_fail/upgrade.Counter.xs"})),
            json!({"ok": null})
        );
    }
    rt.run_until(Duration::from_secs(2), |r| !r.has_pending());
    let cur_after_fail = rt.current(id1).expect("退回后旧线仍应存在");
    assert_eq!(rt.state(cur_after_fail), Some(State::Active));
    {
        let tf = Tools::bind(&rt, cur_after_fail).unwrap();
        let reason = call_val(&tf, "last_reason", json!({}));
        assert!(reason.as_str().is_some_and(|s| s.contains("bad-v-fail")), "RS2 应记录失败原因: {reason}");
        assert_eq!(call_val(&tf, "bump", json!({})), json!(3), "RS2 退回后 keep 应保留为 2 -> 3");

        // RS2: 换到 v_wait_fail（先 wait 再 fail）-> 退回旧版本，last_reason 更新
        assert_eq!(
            call_val(&tf, "upgrade_to", json!({"path": "v_wait_fail/upgrade.Counter.xs"})),
            json!({"ok": null})
        );
    }
    rt.run_until(Duration::from_secs(2), |r| !r.has_pending());
    let cur_after_wf = rt.current(id1).unwrap();
    {
        let tw = Tools::bind(&rt, cur_after_wf).unwrap();
        let reason = call_val(&tw, "last_reason", json!({}));
        assert!(reason.as_str().is_some_and(|s| s.contains("bad-after-wait")), "RS2 wait+fail 原因: {reason}");

        // RS3 (busy) + RS1 (登记后删除镜像文件仍换成功，keep=3 保留，var 重置为 20，主版本 @2)
        let r_twice = call_val(&tw, "upgrade_twice", json!({"path": "v2/upgrade.Counter.xs"}));
        assert_eq!(r_twice, json!({"err": "busy"}), "同一次调用登记两次，第二次应返回 busy");
        // 删除磁盘上的 v2 镜像，第一次登记已读入内容，仍应成功换成 v2
        fs::remove_file(&v2_xs).unwrap();
    }
    let _ = rt.events();
    rt.run_until(Duration::from_secs(2), |r| !r.has_pending());
    let evs = rt.events();
    assert!(
        evs.iter().any(|e| matches!(e, Event::Rewoven { .. })),
        "RS1 应产生 Rewoven 事件: {evs:?}"
    );
    let id_v2 = rt.current(id1).expect("用最早编号 id1 仍能查到 v2");
    assert_ne!(id_v2, cur_after_wf);
    {
        let t2 = Tools::bind(&rt, id_v2).unwrap();
        assert_eq!(call_val(&t2, "last_reason", json!({})), json!(null), "换成功后 last_failure 应清为 none");
        assert_eq!(call_val(&t2, "get_ephem", json!({})), json!(20), "var 应重新初始化为 20");
        assert_eq!(call_val(&t2, "bump", json!({})), json!(13), "keep=3 保留，v2 bump 加 10 得 13");
    }

    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0);
}
