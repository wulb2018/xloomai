//! T4 D1 & D3 跨平台测试：测试内 weave 句柄检查、std.testing 与 host.now/host.mono XIR 往返。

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
    let exe = if cfg!(windows) { "x.exe" } else { "x" };
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_t4_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

#[test]
fn t4_d1_valid_weave_handles_and_std_testing() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("d1_ok");
    fs::write(dir.join("x.pack"), "pack demo_t4 @1.0.0\n").unwrap();
    fs::write(
        dir.join("counter.x"),
        r#"/// 计数接口。
pub interface CounterIface @1 {
    fn get() -> I64
}

/// 计数器线。
strand Counter @1 {
    /// 对外接口。
    give api: CounterIface@1
    var n: I64 = 0

    weave {
        provide api = self
    }

    fn get() -> I64 {
        return n
    }

    /// 增加计数。
    tool add(by: I64) -> I64 {
        set n = n + by
        return n
    }

    /// 预览重置。
    tool reset_preview() -> Preview[I64] {
        draft {
            return 0
        }
        apply(v) {
            set n = v
        }
    }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("counter_test.x"),
        r#"use std.testing

/// 接收具体线句柄的测试辅助函数。
fn add_twice(h: Counter) -> I64 {
    const a = h.add(by: 1)
    const b = h.add(by: 2)
    return a + b
}

test "weave、句柄调用与 std.testing 正常通过" {
    const h = weave Counter
    const v1 = add_twice(h)
    const v2 = h.api.get()
    const jr: Result[String, testing.ToolErr] = testing.call_json(h: h, name: "add", args: "{\"by\":3}")
    const ok_json = match jr {
        ok(s) => s
        err(e) => match e {
            _ => ""
        }
    }
    testing.remove(h)
    expect v1 > 0
    expect v2 >= 0
    expect ok_json.len() >= 0
}
"#,
    )
    .unwrap();

    let out = Command::new(&x).arg("check").arg(&dir).output().unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "T4 D1 合法测试包应通过 x check:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t4_d1_error_diagnostics_x0030_x0470_to_x0473() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("d1_err");

    // 1. 普通文件里 use std.testing -> X0473；weave 线 -> X0030
    let normal_file = dir.join("normal.x");
    fs::write(
        &normal_file,
        r#"use std.testing

/// 线。
strand S @1 {
    weave {
        log("hi")
    }
}

fn bad_weave() {
    const h = weave S
    testing.remove(h)
}
"#,
    )
    .unwrap();
    let res = Command::new(&x).arg("check").arg(&normal_file).output().unwrap();
    let msg = format!("{}{}", String::from_utf8_lossy(&res.stdout), String::from_utf8_lossy(&res.stderr));
    assert_ne!(res.status.code(), Some(0));
    assert!(msg.contains("X0030"), "普通文件里 weave 线应报 X0030:\n{msg}");

    // 单独检查普通文件 use std.testing 报 X0473（无语法错）
    let normal_testing = dir.join("normal_testing.x");
    fs::write(&normal_testing, "use std.testing\nfn f() {\n    log(\"hi\")\n}\n").unwrap();
    let res_t = Command::new(&x).arg("check").arg(&normal_testing).output().unwrap();
    let msg_t = format!("{}{}", String::from_utf8_lossy(&res_t.stdout), String::from_utf8_lossy(&res_t.stderr));
    assert!(msg_t.contains("X0473"), "普通文件 use std.testing 应报 X0473:\n{msg_t}");

    // 2. 包内测试文件的语义错误：X0470, X0471, X0472, X0442
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack err_pkg @1.0.0\n").unwrap();
    fs::write(
        pkg.join("lib.x"),
        r#"/// 记录。
pub record Rec {
    x: I64
}

/// 接口。
pub interface Api @1 {
    fn ping() -> I64
}

/// 线。
strand Svc @1 {
    /// 接口。
    give api: Api@1
    weave {
        provide api = self
    }
    fn ping() -> I64 {
        return 1
    }
    /// 普通工具。
    tool run(n: I64) -> I64 {
        return n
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
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("bad_target_test.x"),
        "test \"X0470\" {\n    const bad_target = weave Rec\n    log(\"\\{bad_target}\")\n}\n",
    )
    .unwrap();
    let out_470 = Command::new(&x).arg("check").arg(&pkg).output().unwrap();
    let combined_470 = format!("{}{}", String::from_utf8_lossy(&out_470.stdout), String::from_utf8_lossy(&out_470.stderr));
    assert!(combined_470.contains("X0470"), "weave 非线名应报 X0470:\n{combined_470}");
    fs::remove_file(pkg.join("bad_target_test.x")).unwrap();

    fs::write(
        pkg.join("lib_test.x"),
        r#"test "检查 X0471/X0472/X0442" {
    const h = weave Svc
    const m1 = h.missing
    const m2 = h.missing()
    const m3 = h.api
    const m4 = h.run
    const m5 = h.api()
    const p = h.prev()
    const xs = [1].map(|n| h.run(n: n))
    expect xs.len() == 1
    log("\{m1},\{m2},\{m3},\{m4},\{m5},\{p}")
}
"#,
    )
    .unwrap();

    let out = Command::new(&x).arg("check").arg(&pkg).output().unwrap();
    let combined = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert_ne!(out.status.code(), Some(0));
    assert!(combined.contains("X0471"), "非法句柄访问应报 X0471:\n{combined}");
    assert!(combined.contains("X0472"), "直接调用 Preview 工具应报 X0472:\n{combined}");
    assert!(combined.contains("X0442"), "lambda 里调工具应报 X0442:\n{combined}");

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t4_d3_host_clock_xir_roundtrip_and_errors() {
    let good = r#"xir 0.2
unit "d3.Rt"
strand "d3.Rt" @1 {
    state size 0 align 1
    weave @d3.Rt.weave frame 4 align 4
}
func @d3.Rt.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = host.now
    v2 = host.mono
    v3 = iadd v1, v2
    v4 = iconst.i32 0
    return v4
}
"#;
    let (unit, diags) = x_xir::check(good);
    assert!(diags.is_empty(), "合法 host.now/mono 应无错误: {diags:?}");
    let printed = x_xir::print(&unit);
    let (_u2, d2) = x_xir::check(&printed);
    assert!(d2.is_empty(), "打印往返后应无错误: {d2:?}");

    // 带参数应报错
    let bad_arg = good.replace("v1 = host.now", "v1 = host.now v0");
    let (_, dbad) = x_xir::check(&bad_arg);
    assert!(!dbad.is_empty(), "host.now 带参数应报错");
}
