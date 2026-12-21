//! T4 D4 & D5 跨平台测试：测试单元 XIR 校验/往返、x lower --tests 降级、show 规则与 together X0474。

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
    let p = std::env::temp_dir().join(format!("x_tester_a_t4u_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

#[test]
fn t4_d4_test_unit_xir_roundtrip_and_diagnostics() {
    let base = fs::read_to_string(
        workspace_root()
            .join("spec")
            .join("xir-examples")
            .join("counter_tests.xir"),
    )
    .unwrap();

    // 1. 合法测试单元校验与打印往返
    let (unit, diags) = x_xir::check(&base);
    assert!(diags.is_empty(), "counter_tests.xir 应无错误: {diags:?}");
    let printed = x_xir::print(&unit);
    let (_u2, d2) = x_xir::check(&printed);
    assert!(d2.is_empty(), "打印往返后应无错误: {d2:?}");

    // 2. xir 0.1 写 test 单元报 X1013
    let v01 = base.replace("xir 0.2", "xir 0.1");
    let (_, d01) = x_xir::check(&v01);
    assert!(d01.iter().any(|d| d.code == "X1013"), "0.1 test 单元应报 X1013: {d01:?}");

    // 3. 普通单元里写 target/test/expect 报 X1011，写测试操作报 X1014
    let normal_with_test = r#"xir 0.2
unit "n.U"
target t0 "n.S" {
    tool f() -> "I64"
}
strand "n.U" @1 {
    state size 0 align 1
    weave @n.U.weave frame 4 align 4
}
func @n.U.weave(ptr) -> (i32) step {
b0(v0: ptr):
    host.expect_fail 0, v0
    v1 = iconst.i32 0
    return v1
}
"#;
    let (_, dn) = x_xir::check(normal_with_test);
    assert!(dn.iter().any(|d| d.code == "X1011"), "普通单元写 target 应报 X1011: {dn:?}");
    assert!(dn.iter().any(|d| d.code == "X1014"), "普通单元写 host.expect_fail 应报 X1014: {dn:?}");

    // 4. target 重名 / 工具重名 / give 版本不符报 X1011；接口未声明报 X1003
    let dup_target = base.replace(
        "target t0 \"counter.Counter\" {",
        "target t0 \"counter.Other\" {\n}\ntarget t0 \"counter.Counter\" {",
    );
    assert!(x_xir::check(&dup_target).1.iter().any(|d| d.code == "X1011"));

    let bad_ver = base.replace("give count \"counter.Count\" @1", "give count \"counter.Count\" @2");
    assert!(x_xir::check(&bad_ver).1.iter().any(|d| d.code == "X1011"));

    let missing_iface = base.replace("give count \"counter.Count\" @1", "give count \"counter.Missing\" @1");
    assert!(x_xir::check(&missing_iface).1.iter().any(|d| d.code == "X1003"));

    // 5. test 指向不存在函数报 X1003，指向非 step call 报 X1008
    let missing_fn = base.replace("@counter.tests.0 at", "@counter.tests.nope at");
    assert!(x_xir::check(&missing_fn).1.iter().any(|d| d.code == "X1003"));

    let bad_kind = base.replace("step call frame 80 align 8", "entry");
    assert!(x_xir::check(&bad_kind).1.iter().any(|d| d.code == "X1008"));

    // 6. expect 编号不从 0 连续报 X1011；show 偏移未对齐报 X1010；重复 show 源码报 X1011
    let bad_exp_id = base
        .replace("expect 0 at", "expect 1 at")
        .replace("host.expect_fail 0,", "host.expect_fail 1,");
    assert!(x_xir::check(&bad_exp_id).1.iter().any(|d| d.code == "X1011"));

    let bad_align = base.replace("show \"c.count.value()\" \"I64\" at 0", "show \"c.count.value()\" \"I64\" at 3");
    assert!(x_xir::check(&bad_align).1.iter().any(|d| d.code == "X1010"));

    let dup_show = base.replace(
        "show \"c.count.value()\" \"I64\" at 0",
        "show \"c.count.value()\" \"I64\" at 0\n    show \"c.count.value()\" \"I64\" at 8",
    );
    assert!(x_xir::check(&dup_show).1.iter().any(|d| d.code == "X1011"));

    // 7. host.weave / host.expect_fail 引用不存在目标或编号报 X1003；host.state 报 X1009
    let bad_weave = base.replace("host.weave t0,", "host.weave t99,");
    assert!(x_xir::check(&bad_weave).1.iter().any(|d| d.code == "X1003"));

    let bad_fail_id = base.replace("host.expect_fail 0,", "host.expect_fail 99,");
    assert!(x_xir::check(&bad_fail_id).1.iter().any(|d| d.code == "X1003"));

    let use_state = base.replace("v1 = load.i32 v0, 0", "v99 = host.state\n    v1 = load.i32 v0, 0");
    assert!(x_xir::check(&use_state).1.iter().any(|d| d.code == "X1009"));
}

#[test]
fn t4_d5_lower_tests_show_rules_and_together_x0474() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("d5_lower");
    fs::write(dir.join("x.pack"), "pack d5_demo @1.0.0\n").unwrap();
    fs::write(
        dir.join("svc.x"),
        r#"/// 简单工具线。
strand Svc @1 {
    /// 加一。
    tool inc(n: I64) -> I64 {
        return n + 1
    }
    /// 未被测试用到的工具。
    tool unused_tool() -> I64 {
        return 0
    }
}
"#,
    )
    .unwrap();
    fs::write(
        dir.join("svc_test.x"),
        r#"/// 测试文件里的辅助线。
strand Helper @1 {
    /// 辅助工具。
    tool ping() -> I64 {
        return 1
    }
}

const c_ten: I64 = 10

fn is_pos(v: I64) -> Bool {
    return v > 0
}

test "and 拆分与 show 规则" {
    const h = weave Svc
    const a = h.inc(n: 1)
    const b = h.inc(n: 2)
    expect a == 2 and b < c_ten
    expect a == 1 or b > 2
    expect not (a == 5)
    expect is_pos(a)
}

test "together 里调用工具允许" {
    const h = weave Svc
    const r = together {
        x: h.inc(n: 1)
        y: h.inc(n: 2)
    }
    expect r.x == 2 and r.y == 3
}
"#,
    )
    .unwrap();

    // 1. 不写 --tests 或写 --xir 0.1 时不生成 .tests.xir
    let out_no = dir.join("out_no");
    assert_eq!(Command::new(&x).args(["lower"]).arg(&dir).args(["--out"]).arg(&out_no).output().unwrap().status.code(), Some(0));
    assert!(!out_no.join("d5_demo.tests.xir").exists());

    let out_01 = dir.join("out_01");
    assert_eq!(Command::new(&x).args(["lower", "--tests", "--xir", "0.1"]).arg(&dir).args(["--out"]).arg(&out_01).output().unwrap().status.code(), Some(0));
    assert!(!out_01.join("d5_demo.tests.xir").exists());

    // 2. --tests（默认 0.2）生成 d5_demo.tests.xir 与测试文件里的线 d5_demo.Helper.xir，全部通过 x xir
    let out_t = dir.join("out_tests");
    let res = Command::new(&x).args(["lower", "--tests"]).arg(&dir).args(["--out"]).arg(&out_t).output().unwrap();
    assert_eq!(res.status.code(), Some(0), "lower --tests 失败:\n{}", String::from_utf8_lossy(&res.stderr));
    let tests_xir = out_t.join("d5_demo.tests.xir");
    assert!(tests_xir.exists(), "应生成 d5_demo.tests.xir");
    assert!(out_t.join("d5_demo.Helper.xir").exists(), "测试文件里的线应生成独立单元");

    let chk = Command::new(&x).args(["xir"]).arg(&out_t).output().unwrap();
    assert_eq!(chk.status.code(), Some(0), "x xir 校验失败:\n{}", String::from_utf8_lossy(&chk.stderr));

    let text = fs::read_to_string(&tests_xir).unwrap();
    // target 只列用到的工具 inc，不列 unused_tool
    assert!(text.contains("tool inc(") && !text.contains("unused_tool"), "{text}");
    // 顶层 and 拆分成多个连续 expect（0, 1, 2, 3, 4, 5, 6）
    assert!(text.contains("expect 0 at") && text.contains("expect 1 at") && text.contains("expect 2 at"), "{text}");
    // 常量 c_ten 与字面量 2 不出现在 show，a 和 b 出现在 show
    assert!(text.contains("show \"a\"") && text.contains("show \"b\""), "{text}");
    assert!(!text.contains("show \"c_ten\""), "常量不应出现在 show:\n{text}");

    // 3. together 分支里写 weave 或 testing.remove 报 X0474
    let bad_dir = temp_dir("d5_x0474");
    fs::write(bad_dir.join("x.pack"), "pack bad474 @1.0.0\n").unwrap();
    fs::write(bad_dir.join("s.x"), "/// s\nstrand S @1 {\n    weave {\n        log(\"hi\")\n    }\n}\n").unwrap();
    fs::write(
        bad_dir.join("s_test.x"),
        r#"use std.testing
test "together 禁 weave 与 remove" {
    const h = weave S
    const r = together {
        a: weave S
        b: testing.remove(h)
    }
    log("\{r.a}")
}
"#,
    )
    .unwrap();
    let res474 = Command::new(&x).args(["check"]).arg(&bad_dir).output().unwrap();
    let msg474 = format!("{}{}", String::from_utf8_lossy(&res474.stdout), String::from_utf8_lossy(&res474.stderr));
    assert!(msg474.contains("X0474"), "together 里 weave/remove 应报 X0474:\n{msg474}");

    let _ = fs::remove_dir_all(&dir);
    let _ = fs::remove_dir_all(&bad_dir);
}
