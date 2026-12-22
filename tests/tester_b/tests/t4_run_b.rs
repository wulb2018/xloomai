//! T4 D6 & TH5–TH8 Windows x64 MSVC 端到端运行测试：x test 运行、JSON 报告、假提供方、act 逆序撤销、超时与反复拆出。
#![cfg(target_arch = "x86_64")]

use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn x_bin() -> PathBuf {
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(format!("x{}", std::env::consts::EXE_SUFFIX));
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(format!("x{}", std::env::consts::EXE_SUFFIX))
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_b_t4_run_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

#[test]
fn t4_d6_th5_to_th8_run_json_fake_provider_act_undo_and_timeout() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("d6_th");
    fs::write(dir.join("x.pack"), "pack run_demo @1.0.0\n").unwrap();
    fs::write(
        dir.join("app.x"),
        r#"/// 计数器接口（含可撤销 act）。
pub interface Store @1 {
    fn get() -> I64
    act add(n: I64) -> I64 commutes
}

/// 嵌套结果记录。
pub record Report {
    label: String
    total: I64
}

/// 消费方线：依赖 Store。
strand Consumer @1 {
    need store: Store@1
    weave {
        const _v = do store.add(n: 10)
        log("\{_v}")
    }
    /// 读取报告。
    tool read_report(tag: String len 1..=8) -> Report {
        return Report { label: copy(tag), total: store.get() }
    }
    /// 触发 fail。
    tool boom() -> I64 {
        fail("exploded")
    }
}
"#,
    )
    .unwrap();
    // 修正 `_v` 为 `init_v`
    let app_fixed = fs::read_to_string(dir.join("app.x")).unwrap().replace("_v", "init_v");
    fs::write(dir.join("app.x"), app_fixed).unwrap();

    fs::write(
        dir.join("app_test.x"),
        r#"use std.testing

/// 测试文件里的假提供方。
strand FakeStore @1 {
    /// 提供 Store。
    give store: Store@1
    var n: I64 = 0
    weave {
        provide store = self
    }
    fn get() -> I64 {
        return n
    }
    act add(by: I64) -> I64 commutes {
        forward {
            set n = n + by
            return n
        }
        backward {
            set n = n - by
        }
    }
}

test "TH5+TH6+TH7 假提供方先到/后到、remove 后嵌套值可读、act 逆序撤销" {
    const s = weave FakeStore
    const c = weave Consumer
    const rep = c.read_report(tag: "ok")
    expect rep.total == 10
    expect rep.label == "ok"
    testing.remove(c)
    // 重复 remove 不报错
    testing.remove(c)
    // remove c 后，Consumer 织入时的 do store.add(10) 已撤销，且 rep 仍可读
    expect s.store.get() == 0
    expect rep.label == "ok"
}

test "D6 together 并发调用工具与 call_json 错误码" {
    weave FakeStore
    const c = weave Consumer
    const both = together {
        a: c.read_report(tag: "one")
        b: c.read_report(tag: "two")
    }
    const no_t = testing.call_json(h: c, name: "missing_tool", args: "{}")
    const bad_a = testing.call_json(h: c, name: "read_report", args: "{\"tag\":\"\"}")
    const is_no_t = match no_t {
        ok(_) => false
        err(_) => true
    }
    const is_bad_a = match bad_a {
        ok(_) => false
        err(_) => true
    }
    expect both.a.total == 10 and both.b.total == 10 and is_no_t and is_bad_a
}

test "D6 缺依赖的线调用工具失败(tool)" {
    const c = weave Consumer
    const r = c.read_report(tag: "x")
    expect r.total == 0
}

test "D6 fail 失败原因(fail)" {
    fail("deliberate")
}

test "D6 后续测试不受前面失败影响" {
    expect 1 + 1 == 2
}
"#,
    )
    .unwrap();
    // 修正 FakeStore.add 参数名为 n（匹配 Store.add(n: I64)），避免字段 n 和参数 n 重名
    let t_fixed = fs::read_to_string(dir.join("app_test.x"))
        .unwrap()
        .replace("var n: I64 = 0", "var cur: I64 = 0")
        .replace("return n", "return cur")
        .replace("act add(by: I64)", "act add(n: I64)")
        .replace("set n = n + by", "set cur = cur + n")
        .replace("set n = n - by", "set cur = cur - n");
    fs::write(dir.join("app_test.x"), t_fixed).unwrap();

    // 1. --json 全量运行
    let out = Command::new(&x).args(["test", "--json"]).arg(&dir).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(1), "应有 3 通过 2 失败:\nstdout={stdout}\nstderr={stderr}");

    let lines: Vec<Value> = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("非法 JSON: {e}\n{l}")))
        .collect();
    let summary = lines.last().unwrap();
    assert_eq!(summary["summary"]["pass"], 3, "{stdout}");
    assert_eq!(summary["summary"]["fail"], 2, "{stdout}");
    assert_eq!(summary["summary"]["skip"], 0, "{stdout}");

    // 缺依赖调用工具 -> reason = "tool"；fail(...) -> reason = "fail"
    let dep_fail = lines.iter().find(|v| v["test"].as_str().is_some_and(|s| s.contains("缺依赖"))).unwrap();
    assert_eq!(dep_fail["reason"], "tool", "{dep_fail}");
    let explicit_fail = lines.iter().find(|v| v["test"].as_str().is_some_and(|s| s.contains("fail 失败"))).unwrap();
    assert_eq!(explicit_fail["reason"], "fail", "{explicit_fail}");

    // 2. -k 过滤只运行选中的 1 条且通过
    let rk = Command::new(&x).args(["test", "-k", "后续测试"]).arg(&dir).output().unwrap();
    assert_eq!(rk.status.code(), Some(0), "-k 只运行通过项应退出 0:\n{}", String::from_utf8_lossy(&rk.stdout));

    // 3. --timeout 1 结束死循环 -> reason = "timeout"
    let tdir = temp_dir("d6_timeout");
    fs::write(tdir.join("x.pack"), "pack to_demo @1.0.0\n").unwrap();
    fs::write(
        tdir.join("loop_test.x"),
        r#"test "死循环超时" {
    var i: I64 = 0
    while i >= 0 {
        set i = i + 1
    }
    expect i < 0
}
"#,
    )
    .unwrap();
    let rto = Command::new(&x).args(["test", "--timeout", "1", "--json"]).arg(&tdir).output().unwrap();
    let to_out = String::from_utf8_lossy(&rto.stdout);
    assert_eq!(rto.status.code(), Some(1));
    assert!(to_out.contains("\"timeout\""), "--timeout 1 应报告 timeout:\n{to_out}");
}
