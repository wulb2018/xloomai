//! T4 TH1–TH4 Windows x64 MSVC 测试宿主 xtest 专项测试。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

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
    let p = std::env::temp_dir().join(format!("x_tester_a_th_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

// --- TH1: x test 运行 geometry（6 个通过、0 skip）；xhost 拒测试单元、xtest 拒普通线 ---

#[test]
fn t4_th1_geometry_pass_and_host_vs_xtest_rejection() {
    let x = bin_path("x");
    let xhost = bin_path("xhost");
    let xtest = bin_path("xtest");
    assert!(x.exists() && xhost.exists() && xtest.exists(), "请先构建 x, xhost, xtest");

    let geo = workspace_root().join("spec").join("examples").join("geometry");
    let out = Command::new(&x).args(["test", "--json"]).arg(&geo).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "geometry x test 应全部通过:\nstdout={stdout}\nstderr={stderr}");

    let lines: Vec<Value> = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap_or_else(|e| panic!("非法 JSON 行: {e}\n{l}")))
        .collect();
    let summary = lines.last().expect("summary line");
    assert_eq!(summary["summary"]["pass"], 6, "geometry 应有 6 个通过:\n{stdout}");
    assert_eq!(summary["summary"]["fail"], 0);
    assert_eq!(summary["summary"]["skip"], 0);

    // 分别构建测试单元与普通线镜像，核实 xhost 拒绝测试单元、xtest 拒绝普通线
    let dir = temp_dir("th1_reject");
    let test_xir = workspace_root().join("spec").join("xir-examples").join("counter_tests.xir");
    let test_xs = dir.join("counter_tests.xs");
    let u = x_codegen::read_unit(&fs::read_to_string(&test_xir).unwrap()).unwrap();
    x_codegen::build(&u, &test_xs).unwrap();

    let host_on_test = Command::new(&xhost).arg(&test_xs).output().unwrap();
    assert_ne!(host_on_test.status.code(), Some(0), "普通 xhost 应拒绝测试单元镜像");

    let counting_x = workspace_root().join("runtime").join("host").join("demo").join("counting.x");
    let count_out = dir.join("count");
    assert_eq!(
        Command::new(&x).args(["build"]).arg(&counting_x).args(["--out"]).arg(&count_out).output().unwrap().status.code(),
        Some(0)
    );
    let xtest_on_strand = Command::new(&xtest)
        .arg(count_out.join("counting.Counter.xs"))
        .args(["--index", "0"])
        .output()
        .unwrap();
    assert_ne!(xtest_on_strand.status.code(), Some(0), "xtest 应拒绝普通线镜像");
}

// --- TH2 & TH3: expect 失败值（String/Record/Option/特殊浮点）、独立虚拟时钟、JSON 调用限制、缺失膜/Http 报 offline ---

#[test]
fn t4_th2_th3_expect_values_isolation_json_and_offline() {
    let x = bin_path("x");
    let dir = temp_dir("th2_th3");
    fs::write(dir.join("x.pack"), "pack th_demo @1.0.0\nallow net \"*\"\n").unwrap();
    fs::write(
        dir.join("lib.x"),
        r#"use std.time
use std.net

/// 测试记录。
pub record Item {
    name: String
    score: Option[I64]
}

/// 测试用工具线。
strand Svc @1 {
    /// 推进 1 小时并返回虚拟 Unix 毫秒。
    tool sleep_1h() -> I64 {
        wait 1h
        return time.unix_ms(time.now())
    }
    /// 带限制的工具。
    tool bounded(n: I64 in 1..=10) -> I64 {
        return n * 2
    }
    /// 预览工具。
    tool prev() -> Preview[I64] {
        draft {
            return 1
        }
        apply(v) {
            log("\{v}")
        }
    }
}

/// 需要联网的线（测试里无假提供方时应 offline）。
strand NetCli @1 {
    need http: net.Http@1
    /// 发起请求。
    tool ping() -> Result[I64, net.NetErr] {
        const r = http.get(url: "https://example.com")?
        return ok(widen(r.status))
    }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("lib_test.x"),
        r#"use std.testing

test "TH2 expect 失败带 String、记录、Option 与特殊浮点" {
    const rec = Item { name: "你好", score: some(42) }
    const nan_v = 0.0 / 0.0
    const inf_v = 1.0 / 0.0
    expect rec.name == "wrong"
    log("\{nan_v},\{inf_v}")
}

test "TH3 虚拟时间从 0 起步且每测试独立 A" {
    const h = weave Svc
    const t = h.sleep_1h()
    expect t == 946684800000 + 3600000
}

test "TH3 虚拟时间从 0 起步且每测试独立 B" {
    const h = weave Svc
    const t = h.sleep_1h()
    expect t == 946684800000 + 3600000
}

test "TH3 call_json 限制与预览拒绝" {
    const h = weave Svc
    const ok_r = testing.call_json(h: h, name: "bounded", args: "{\"n\":5}")
    const bad_r = testing.call_json(h: h, name: "bounded", args: "{\"n\":99}")
    const prev_r = testing.call_json(h: h, name: "prev", args: "{}")
    const ok_val = match ok_r {
        ok(s) => s
        err(_) => "err"
    }
    const is_bad = match bad_r {
        ok(_) => false
        err(_) => true
    }
    const is_prev_err = match prev_r {
        ok(_) => false
        err(_) => true
    }
    expect ok_val == "10" and is_bad and is_prev_err
}

test "TH3 缺假 Http 提供方时报 offline" {
    const h = weave NetCli
    const r = h.ping()
    const is_offline = match r {
        ok(_) => false
        err(_) => true
    }
    expect is_offline
}
"#,
    )
    .unwrap();

    let out = Command::new(&x).args(["test", "--json"]).arg(&dir).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert_eq!(out.status.code(), Some(1), "应有 1 失败 4 通过:\n{stdout}");

    let lines: Vec<Value> = stdout
        .lines()
        .filter(|l| !l.trim().is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    // 第 1 个测试失败但后续 4 个均通过
    assert_eq!(lines[0]["status"], "fail");
    assert_eq!(lines[0]["reason"], "expect");
    let vals = lines[0]["expect"]["values"].as_array().expect("expect.values array");
    assert!(vals.iter().any(|v| v["value"] == "你好"), "失败值应含 rec.name=\"你好\": {vals:?}");

    assert_eq!(lines[4]["status"], "fail");
    assert_eq!(lines[4]["reason"], "offline", "缺假 Http 提供方应报 offline: {}", lines[4]);

    let summary = lines.last().unwrap();
    assert_eq!(summary["summary"]["pass"], 3, "应有 3 通过 2 失败:\n{stdout}");
    assert_eq!(summary["summary"]["fail"], 2);
    assert_eq!(summary["summary"]["skip"], 0);
}
