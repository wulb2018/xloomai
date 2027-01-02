//! 第 14 轮语言与标准库测试（tests/scope/R14-language-claude.md：LB1–LB5、LM1–LM5、LS1–LS10、LD1–LD5、LA1–LA7）。
#![cfg(target_arch = "x86_64")]

use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;
use x_agent::{Response, Tools};
use x_runtime::{Runtime, State};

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
    let p = std::env::temp_dir().join(format!("x_tester_a_r14_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

fn run_x_test_json(pkg: &Path) -> (Option<i32>, Vec<Value>, String, String) {
    let x = bin_path("x");
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let out = Command::new(&x)
        .arg("test")
        .arg(pkg)
        .arg("--json")
        .output()
        .expect("run x test");
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let mut lines = Vec::new();
    for line in stdout.lines().filter(|l| !l.trim().is_empty()) {
        let v: Value = serde_json::from_str(line)
            .unwrap_or_else(|e| panic!("x test --json 行不是合法 JSON: {e}\nline={line}\nstderr={stderr}"));
        lines.push(v);
    }
    (out.status.code(), lines, stdout, stderr)
}

fn assert_x_test_all_pass(pkg: &Path, expected_min_cases: i64) {
    let (code, lines, stdout, stderr) = run_x_test_json(pkg);
    assert_eq!(
        code,
        Some(0),
        "x test {:?} 应全部通过:\nstdout={stdout}\nstderr={stderr}",
        pkg
    );
    let summary = lines.last().expect("summary line");
    let total = summary["summary"]["total"].as_i64().unwrap_or(0);
    let pass = summary["summary"]["pass"].as_i64().unwrap_or(0);
    let fail = summary["summary"]["fail"].as_i64().unwrap_or(0);
    let skip = summary["summary"]["skip"].as_i64().unwrap_or(0);
    assert!(
        total >= expected_min_cases && pass == total && fail == 0 && skip == 0,
        "汇总应全部通过且至少 {expected_min_cases} 条: {summary}\nstdout={stdout}\nstderr={stderr}"
    );
}

fn check_single_source(dir: &Path, name: &str, src: &str) -> Vec<(String, String, u32, String)> {
    let p = dir.join(name);
    fs::write(&p, src).unwrap();
    let report = x_sema::check_paths(&[p.to_str().unwrap()]).unwrap();
    assert!(report.io_errors.is_empty(), "io_errors: {:?}", report.io_errors);
    report
        .diags
        .into_iter()
        .map(|fd| {
            let sev = if fd.diag.is_warning() { "warning" } else { "error" };
            (sev.to_string(), fd.diag.code.to_string(), fd.diag.line, fd.diag.message)
        })
        .collect()
}

fn build_x(src: &Path, out: &Path) {
    let res = Command::new(bin_path("x"))
        .arg("build")
        .arg(src)
        .arg("--out")
        .arg(out)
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

// ============================================================================
// LB1–LB5: 位运算和整数
// ============================================================================

#[test]
fn r14_lb1_to_lb5_bitwise_and_integers() {
    let dir = temp_dir("lb");

    // --- LB1, LB4, LB5 正常计算（参考值由 Rust 精确计算后写入 X 测试逐项比对） ---
    let pkg = dir.join("lb_pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack lbpkg @1.0.0\n").unwrap();

    let (i8a, i8b, i8s): (i8, i8, i8) = (-46, 85, 5);
    let (i16a, i16b, i16s): (i16, i16, i16) = (-12345, 23456, 13);
    let (i32a, i32b): (i32, i32) = (-1_000_000, 12_345_678);
    let (i64a, i64b): (i64, i64) = (-1_000_000_000_000, 1_234_567_890_123);
    let (u8a, u8b): (u8, u8) = (0xAA, 0x3C);
    let (u16a, u16b): (u16, u16) = (0xABCD, 0x1234);
    let (u32a, u32b): (u32, u32) = (0xDEAD_BEEF, 0x1234_5678);
    let (u64a, u64b): (u64, u64) = (0xF0F0_F0F0_1234_5678, 0x0F0F_F0F0_8765_4321);
    let b1: u8 = 0xB4;

    let lb_src = format!(
        r#"use std.math

test "LB1 8种整数全部位运算对照" {{
    // I8
    const i8a: I8 = {i8a}
    const i8b: I8 = {i8b}
    expect (i8a & i8b) == {i8_and}
    expect (i8a | i8b) == {i8_or}
    expect (i8a ^ i8b) == {i8_xor}
    expect (~i8a) == {i8_not}
    const i8s: I8 = {i8s}
    expect (i8s << 2) == {i8_shl}
    expect (i8a >> 2) == {i8_shr}
    expect (math.min_i8 >> 7) == -1

    // I16
    const i16a: I16 = {i16a}
    const i16b: I16 = {i16b}
    expect (i16a & i16b) == {i16_and}
    expect (i16a | i16b) == {i16_or}
    expect (i16a ^ i16b) == {i16_xor}
    expect (~i16a) == {i16_not}
    const i16s: I16 = {i16s}
    expect (i16s << 4) == {i16_shl}
    expect (i16a >> 3) == {i16_shr}
    expect (math.min_i16 >> 15) == -1

    // I32
    const i32a: I32 = {i32a}
    const i32b: I32 = {i32b}
    expect (i32a & i32b) == {i32_and}
    expect (i32a | i32b) == {i32_or}
    expect (i32a ^ i32b) == {i32_xor}
    expect (~i32a) == {i32_not}
    expect (i32b << 3) == {i32_shl}
    expect (i32a >> 4) == {i32_shr}
    expect (math.min_i32 >> 31) == -1

    // I64
    const i64a: I64 = {i64a}
    const i64b: I64 = {i64b}
    expect (i64a & i64b) == {i64_and}
    expect (i64a | i64b) == {i64_or}
    expect (i64a ^ i64b) == {i64_xor}
    expect (~i64a) == {i64_not}
    expect (i64b << 5) == {i64_shl}
    expect (i64a >> 10) == {i64_shr}
    expect (math.min_i64 >> 63) == -1

    // U8
    const u8a: U8 = {u8a}
    const u8b: U8 = {u8b}
    expect (u8a & u8b) == {u8_and}
    expect (u8a | u8b) == {u8_or}
    expect (u8a ^ u8b) == {u8_xor}
    expect (~u8a) == {u8_not}
    const u8zero: U8 = 0
    expect (~u8zero) == 255
    expect (u8b << 2) == {u8_shl}
    expect (u8a >> 4) == {u8_shr}
    expect (math.max_u8 >> 7) == 1

    // U16
    const u16a: U16 = {u16a}
    const u16b: U16 = {u16b}
    expect (u16a & u16b) == {u16_and}
    expect (u16a | u16b) == {u16_or}
    expect (u16a ^ u16b) == {u16_xor}
    expect (~u16a) == {u16_not}
    expect (u16b << 4) == {u16_shl}
    expect (u16a >> 8) == {u16_shr}
    expect (math.max_u16 >> 15) == 1

    // U32
    const u32a: U32 = {u32a}
    const u32b: U32 = {u32b}
    expect (u32a & u32b) == {u32_and}
    expect (u32a | u32b) == {u32_or}
    expect (u32a ^ u32b) == {u32_xor}
    expect (~u32a) == {u32_not}
    expect (u32b << 4) == {u32_shl}
    expect (u32a >> 16) == {u32_shr}
    expect (math.max_u32 >> 31) == 1

    // U64
    const u64a: U64 = {u64a}
    const u64b: U64 = {u64b}
    expect (u64a & u64b) == {u64_and}
    expect (u64a | u64b) == {u64_or}
    expect (u64a ^ u64b) == {u64_xor}
    expect (~u64a) == {u64_not}
    expect (u64b << 8) == {u64_shl}
    expect (u64a >> 32) == {u64_shr}
    expect (math.max_u64 >> 63) == 1

    // 右边可以是任意整数类型
    const shift_u8: U8 = 3
    expect (u64a >> shift_u8) == (u64a >> 3)
}}

test "LB4 wrapping checked pow abs 位计数与循环移位" {{
    // wrapping_*
    expect math.max_u8.wrapping_add(1) == 0
    const u8_0: U8 = 0
    expect u8_0.wrapping_sub(1) == 255
    const u8_200: U8 = 200
    expect u8_200.wrapping_mul(2) == 144

    expect math.max_i8.wrapping_add(1) == math.min_i8
    expect math.min_i8.wrapping_sub(1) == math.max_i8
    expect math.max_i64.wrapping_add(1) == math.min_i64
    expect math.min_i64.wrapping_sub(1) == math.max_i64
    expect math.max_u64.wrapping_add(1) == 0

    // checked_*
    expect math.max_u8.checked_add(1) == none
    expect math.max_u8.checked_add(0) == some(math.max_u8)
    expect u8_0.checked_sub(1) == none
    expect u8_200.checked_mul(2) == none
    expect math.max_i64.checked_add(1) == none
    expect math.min_i64.checked_sub(1) == none
    expect math.min_i64.checked_mul(-1) == none
    const i64_10: I64 = 10
    expect i64_10.checked_mul(20) == some(200)

    // pow
    const z: I64 = 0
    expect z.pow(0) == 1
    expect z.pow(5) == 0
    const two: I64 = 2
    expect two.pow(10) == 1024
    const neg2: I8 = -2
    expect neg2.pow(7) == -128

    // abs
    const m1: I8 = -127
    expect m1.abs() == 127
    const p1: I8 = 42
    expect p1.abs() == 42
    expect (-math.max_i64).abs() == math.max_i64

    // count_ones / leading_zeros / trailing_zeros / rotate_left / rotate_right
    const b0: U8 = 0
    expect b0.count_ones() == 0
    expect b0.leading_zeros() == 8
    expect b0.trailing_zeros() == 8
    const b1: U8 = {b1}
    expect b1.count_ones() == {b1_ones}
    expect b1.leading_zeros() == {b1_lz}
    expect b1.trailing_zeros() == {b1_tz}
    expect b1.rotate_left(1) == {b1_rol1}
    expect b1.rotate_right(1) == {b1_ror1}
    expect b1.rotate_left(9) == {b1_rol1}
    expect b1.rotate_left(-1) == {b1_ror1}
}}

test "LB5 wrap_to 截断与符号扩展" {{
    expect wrap_to[U8](300) == 44
    expect wrap_to[I8](200) == -56
    expect wrap_to[U16](-1) == 65535
    expect wrap_to[I64](math.max_u64) == -1
    const s8: I8 = -56
    expect wrap_to[I16](s8) == -56
    const u8v: U8 = 200
    expect wrap_to[U16](u8v) == 200
}}
"#,
        i8_and = i8a & i8b,
        i8_or = i8a | i8b,
        i8_xor = i8a ^ i8b,
        i8_not = !i8a,
        i8_shl = i8s << 2,
        i8_shr = i8a >> 2,
        i16_and = i16a & i16b,
        i16_or = i16a | i16b,
        i16_xor = i16a ^ i16b,
        i16_not = !i16a,
        i16_shl = i16s << 4,
        i16_shr = i16a >> 3,
        i32_and = i32a & i32b,
        i32_or = i32a | i32b,
        i32_xor = i32a ^ i32b,
        i32_not = !i32a,
        i32_shl = i32b << 3,
        i32_shr = i32a >> 4,
        i64_and = i64a & i64b,
        i64_or = i64a | i64b,
        i64_xor = i64a ^ i64b,
        i64_not = !i64a,
        i64_shl = i64b << 5,
        i64_shr = i64a >> 10,
        u8_and = u8a & u8b,
        u8_or = u8a | u8b,
        u8_xor = u8a ^ u8b,
        u8_not = !u8a,
        u8_shl = u8b << 2,
        u8_shr = u8a >> 4,
        u16_and = u16a & u16b,
        u16_or = u16a | u16b,
        u16_xor = u16a ^ u16b,
        u16_not = !u16a,
        u16_shl = u16b << 4,
        u16_shr = u16a >> 8,
        u32_and = u32a & u32b,
        u32_or = u32a | u32b,
        u32_xor = u32a ^ u32b,
        u32_not = !u32a,
        u32_shl = u32b << 4,
        u32_shr = u32a >> 16,
        u64_and = u64a & u64b,
        u64_or = u64a | u64b,
        u64_xor = u64a ^ u64b,
        u64_not = !u64a,
        u64_shl = u64b << 8,
        u64_shr = u64a >> 32,
        b1_ones = b1.count_ones(),
        b1_lz = b1.leading_zeros(),
        b1_tz = b1.trailing_zeros(),
        b1_rol1 = b1.rotate_left(1),
        b1_ror1 = b1.rotate_right(1),
    );
    fs::write(pkg.join("lb_test.x"), lb_src).unwrap();
    assert_x_test_all_pass(&pkg, 3);

    // --- LB2 运行时移位越界断线（含文件和行号）及 LB4 溢出/负数 pow/min abs 断线 ---
    let fault_pkg = dir.join("lb_faults");
    fs::create_dir_all(&fault_pkg).unwrap();
    fs::write(fault_pkg.join("x.pack"), "pack lbfaults @1.0.0\n").unwrap();
    fs::write(
        fault_pkg.join("faults_test.x"),
        r#"use std.math

fn shl_u8(x: U8, n: I64) -> U8 {
    return x << n
}

fn shr_i64(x: I64, n: I64) -> I64 {
    return x >> n
}

test "LB2 左移等于位宽断线" {
    const r = shl_u8(x: 1, n: 8)
    expect r == 0
}

test "LB2 右移负数位断线" {
    const r = shr_i64(x: 10, n: -1)
    expect r == 0
}

test "LB4 pow 负数次方断线" {
    const two: I64 = 2
    const r = two.pow(-1)
    expect r == 0
}

test "LB4 pow 溢出断线" {
    const two: I8 = 2
    const r = two.pow(7)
    expect r == 0
}

test "LB4 min_i64 abs 断线" {
    const r = math.min_i64.abs()
    expect r == 0
}
"#,
    )
    .unwrap();
    let (code, lines, stdout, stderr) = run_x_test_json(&fault_pkg);
    assert_eq!(code, Some(1), "LB2/LB4 断线用例应失败(退出码 1):\nstdout={stdout}\nstderr={stderr}");
    let case_lines: Vec<&Value> = lines.iter().filter(|v| v.get("test").is_some()).collect();
    assert_eq!(case_lines.len(), 5, "应有 5 条断线测试: {stdout}");
    for c in &case_lines {
        assert_eq!(c["status"], "fail", "断线测试必须 fail: {c}");
        assert_eq!(c["reason"], "fail", "断线 reason 应为 fail: {c}");
        let msg = c["message"].as_str().unwrap_or("");
        assert!(
            msg.contains("faults_test.x:"),
            "LB2/LB4 断线原因应带文件名和行号: msg={msg} full={c}"
        );
    }

    // --- LB2 编译期字面量移位越界 X0321、LB3 混写不加括号 X0301、LB5 小数传给 wrap 报错 ---
    let check_dir = dir.join("lb_check");
    fs::create_dir_all(&check_dir).unwrap();

    // LB2 字面量移位越界
    let d_shl = check_single_source(
        &check_dir,
        "lb2_lit_oob.x",
        "fn f(a: U8, b: I64) -> I64 {\n    const x = a << 8\n    const y = b >> -1\n    return widen(x) + y\n}\n",
    );
    assert!(
        d_shl.iter().filter(|(_, c, _, _)| c == "X0321").count() >= 2,
        "LB2 字面量移位 >= 位宽或负数应报 X0321: {d_shl:?}"
    );

    // LB3: a & b == c 合法（级别 3 高于级别 2）；同类连写 a & b & c / a << 1 << 1 合法；a | b & c、a & b ^ c、a + b & c 报 X0301
    let d_lb3_ok = check_single_source(
        &check_dir,
        "lb3_ok.x",
        "fn f(a: I64, b: I64, c: I64) -> Bool {\n    const x = a & b & c\n    const y = a << 1 << 1\n    return a & b == c and x == y\n}\n",
    );
    assert!(d_lb3_ok.is_empty(), "a & b == c、同类连写应合法: {d_lb3_ok:?}");

    let d_lb3_mix = check_single_source(
        &check_dir,
        "lb3_mix.x",
        "fn f(a: I64, b: I64, c: I64) -> I64 {\n    const x = a | b & c\n    const y = a & b ^ c\n    const z = a + b & c\n    return (x + y) + z\n}\n",
    );
    assert!(
        d_lb3_mix.iter().filter(|(_, c, _, _)| c == "X0301").count() >= 3,
        "LB3 混写不同位运算/算术不加括号应报 X0301: {d_lb3_mix:?}"
    );

    // LB5: 小数传给 wrap_to / 目标是小数均报错
    let d_lb5 = check_single_source(
        &check_dir,
        "lb5_float.x",
        "fn f(x: F64, n: I64) -> U8 {\n    const a = wrap_to[U8](x)\n    const b = wrap_to[F64](n)\n    if b > 0.0 {\n        return a\n    }\n    return a\n}\n",
    );
    assert!(
        d_lb5.iter().filter(|(s, _, _, _)| s == "error").count() >= 2,
        "LB5 小数传给 wrap_to 或目标为小数应报错: {d_lb5:?}"
    );

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// LM1–LM5: match 模式、穷尽、条件与诊断
// ============================================================================

#[test]
fn r14_lm1_to_lm5_match_patterns_exhaustiveness_and_guards() {
    let dir = temp_dir("lm");

    // --- LM1, LM2, LM3, LM4 端到端运行测试 ---
    let pkg = dir.join("lm_pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack lmpkg @1.0.0\n").unwrap();
    fs::write(
        pkg.join("lm_test.x"),
        r#"/// 坐标点。
record Point {
    x: I64
    y: I64
}

/// 包装项。
choice Boxed {
    pair(pt: Point)
    tags(items: List[String])
    code(num: U8)
}

fn classify_u8(v: U8) -> String {
    // LM1: 三段拼满 U8，不用写 _
    return match v {
        0..=99 => "low"
        100..=199 => "mid"
        200..=255 => "high"
    }
}

fn classify_char(c: Char) -> String {
    return match c {
        'a'..='z' => "lower"
        'A'..='Z' => "upper"
        '0'..='9' => "digit"
        _ => "other"
    }
}

fn inspect_list(xs: List[I64]) -> String {
    return match xs {
        [] => "empty"
        [only] => "one:\{only}"
        [a, b] => "two:\{a},\{b}"
        [first, ..rest] => "many:\{first},len=\{rest.len()}"
    }
}

fn inspect_last(xs: List[I64]) -> I64 {
    return match xs {
        [.., last] => last
        [] => -1
    }
}

fn wait_even(n: I64) -> Bool {
    wait 1ms
    return (n % 2) == 0
}

test "LM1 范围分支占满 U8 与字符范围" {
    expect classify_u8(0) == "low"
    expect classify_u8(99) == "low"
    expect classify_u8(100) == "mid"
    expect classify_u8(199) == "mid"
    expect classify_u8(200) == "high"
    expect classify_u8(255) == "high"
    expect classify_char('m') == "lower"
    expect classify_char('Z') == "upper"
    expect classify_char('5') == "digit"
    expect classify_char('汉') == "other"
}

test "LM2 记录、列表、并列与嵌套模式" {
    const p1 = Point { x: 0, y: 7 }
    const p2 = Point { x: 3, y: 9 }
    const r1 = match p1 {
        Point { x: 0, y } => y * 10
        Point { x, .. } => x
    }
    const r2 = match p2 {
        Point { x: 0, y } => y * 10
        Point { x, .. } => x
    }
    expect r1 == 70
    expect r2 == 3

    expect inspect_list([]) == "empty"
    expect inspect_list([42]) == "one:42"
    expect inspect_list([1, 2]) == "two:1,2"
    expect inspect_list([10, 20, 30, 40]) == "many:10,len=3"
    expect inspect_last([]) == -1
    expect inspect_last([5, 6, 7]) == 7

    // 并列模式绑定同名变量 + 嵌套
    const items: List[Boxed] = [
        Boxed.pair(Point { x: 1, y: 2 }),
        Boxed.pair(Point { x: 2, y: 5 }),
        Boxed.code(10),
        Boxed.tags(["a", "b"]),
    ]
    var sum = 0
    for item in items {
        const v = match item {
            Boxed.pair(Point { x: 1, y: n }) | Boxed.pair(Point { x: 2, y: n }) => n
            Boxed.code(c) => widen(c)
            Boxed.tags([head, ..]) => head.len()
            _ => 0
        }
        set sum = sum + v
    }
    expect sum == 18
}

test "LM3 条件分支里调用会等待的函数并向下尝试" {
    const a = match 4 {
        n if wait_even(n) => n * 10
        n => n + 1
    }
    const b = match 5 {
        n if wait_even(n) => n * 10
        n => n + 1
    }
    expect a == 40
    expect b == 6
}
"#,
    )
    .unwrap();
    assert_x_test_all_pass(&pkg, 3);

    // --- LM4: 走不到的分支报警告 X0312 且仍能运行 ---
    let lm4_pkg = dir.join("lm4_pkg");
    fs::create_dir_all(&lm4_pkg).unwrap();
    fs::write(lm4_pkg.join("x.pack"), "pack lm4pkg @1.0.0\n").unwrap();
    let lm4_file = lm4_pkg.join("warn_test.x");
    fs::write(
        &lm4_file,
        r#"fn pick(n: U8) -> I64 {
    return match n {
        0..=255 => 1
        42 => 2
    }
}

test "LM4 带不可达分支警告仍可运行" {
    expect pick(42) == 1
}
"#,
    )
    .unwrap();
    let rep4 = x_sema::check_paths(&[lm4_pkg.to_str().unwrap()]).unwrap();
    assert!(
        rep4.diags.iter().all(|fd| fd.diag.is_warning()),
        "LM4 不应有错误，只能有警告: {:?}",
        rep4.diags
    );
    assert!(
        rep4.diags.iter().any(|fd| fd.diag.code == "X0312" && fd.diag.is_warning()),
        "LM4 不可达分支应报警告 X0312: {:?}",
        rep4.diags
    );
    assert_x_test_all_pass(&lm4_pkg, 1);

    // --- LM1/LM3/LM5 编译期诊断 ---
    let check_dir = dir.join("lm_check");
    fs::create_dir_all(&check_dir).unwrap();

    // LM1: U8 少一个数（100）-> X0310 并给出漏掉的例子
    let d_lm1 = check_single_source(
        &check_dir,
        "lm1_missing_one.x",
        "fn f(v: U8) -> I64 {\n    return match v {\n        0..=99 => 1\n        101..=255 => 2\n    }\n}\n",
    );
    assert!(
        d_lm1.iter().any(|(s, c, _, m)| s == "error" && c == "X0310" && m.contains("100")),
        "LM1 漏掉 100 应报 X0310 并给出例子 100: {d_lm1:?}"
    );

    // LM3: 带条件的分支不算处理完 -> X0310
    let d_lm3 = check_single_source(
        &check_dir,
        "lm3_guard_not_exhaustive.x",
        "fn f(b: Bool) -> I64 {\n    return match b {\n        true if b => 1\n        false => 2\n    }\n}\n",
    );
    assert!(
        d_lm3.iter().any(|(s, c, _, _)| s == "error" && c == "X0310"),
        "LM3 带条件分支不算穷尽，应报 X0310: {d_lm3:?}"
    );

    // LM5a: 并列两边绑定名字不同 -> X0313
    let d_lm5_name = check_single_source(
        &check_dir,
        "lm5_or_names.x",
        "fn f(x: Option[I64]) -> I64 {\n    return match x {\n        some(a) | some(b) => 1\n        none => 0\n    }\n}\n",
    );
    assert!(
        d_lm5_name.iter().any(|(_, c, _, _)| c == "X0313"),
        "LM5 并列绑定名字不同应报 X0313: {d_lm5_name:?}"
    );

    // LM5b: 并列两边同名但类型不同 -> X0313
    let d_lm5_ty = check_single_source(
        &check_dir,
        "lm5_or_types.x",
        "choice Two {\n    a(v: I64)\n    b(v: String)\n}\nfn f(t: Two) -> I64 {\n    return match t {\n        a(v) | b(v) => 1\n    }\n}\n",
    );
    assert!(
        d_lm5_ty.iter().any(|(_, c, _, _)| c == "X0313"),
        "LM5 并列同名绑定类型不同应报 X0313: {d_lm5_ty:?}"
    );

    // LM5c: 记录写了错误类型 -> X0311；未知字段 -> X0170/X0311（见 F-A-012）；重复字段 -> X0172/X0314（见 F-A-012）；缺字段没写 .. -> X0314；空范围 -> X0314
    let d_lm5_wrong_rec = check_single_source(
        &check_dir,
        "lm5_rec_wrong_type.x",
        "record P {\n    x: I64\n}\nrecord Q {\n    x: I64\n}\nfn f(p: P) -> I64 {\n    return match p {\n        Q { x } => x\n        _ => 0\n    }\n}\n",
    );
    assert!(
        d_lm5_wrong_rec.iter().any(|(_, c, _, _)| c == "X0311"),
        "LM5 记录类型不符应报 X0311: {d_lm5_wrong_rec:?}"
    );

    let d_lm5_unknown = check_single_source(
        &check_dir,
        "lm5_rec_unknown.x",
        "record P {\n    x: I64\n}\nfn f(p: P) -> I64 {\n    return match p {\n        P { nope: 1, .. } => 1\n        _ => 0\n    }\n}\n",
    );
    assert!(
        d_lm5_unknown.iter().any(|(_, c, _, _)| c == "X0311" || c == "X0170"),
        "LM5 记录未知字段应报错（X0311/X0170，见 F-A-012）: {d_lm5_unknown:?}"
    );

    let d_lm5_dup = check_single_source(
        &check_dir,
        "lm5_rec_dup.x",
        "record P {\n    x: I64\n}\nfn f(p: P) -> I64 {\n    return match p {\n        P { x: 1, x: 2 } => 1\n        _ => 0\n    }\n}\n",
    );
    assert!(
        d_lm5_dup.iter().any(|(_, c, _, _)| c == "X0314" || c == "X0172"),
        "LM5 记录重复字段应报错（X0314/X0172，见 F-A-012）: {d_lm5_dup:?}"
    );

    let d_lm5_miss = check_single_source(
        &check_dir,
        "lm5_rec_miss.x",
        "record P {\n    x: I64\n    y: I64\n}\nfn f(p: P) -> I64 {\n    return match p {\n        P { x } => x\n    }\n}\n",
    );
    assert!(
        d_lm5_miss.iter().any(|(_, c, _, _)| c == "X0314"),
        "LM5 记录缺字段无 .. 应报 X0314: {d_lm5_miss:?}"
    );

    let d_lm5_empty_range = check_single_source(
        &check_dir,
        "lm5_empty_range.x",
        "fn f(n: I64) -> I64 {\n    return match n {\n        9..3 => 1\n        _ => 0\n    }\n}\n",
    );
    assert!(
        d_lm5_empty_range.iter().any(|(_, c, _, _)| c == "X0314"),
        "LM5 空范围 9..3 应报 X0314: {d_lm5_empty_range:?}"
    );

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// LS1–LS10: 标准方法和函数
// ============================================================================

#[test]
fn r14_ls1_to_ls10_std_methods_and_functions() {
    let dir = temp_dir("ls");

    // --- LS1, LS2, LS4, LS5, LS6, LS7, LS8, LS9 端到端测试 ---
    let pkg = dir.join("ls_pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack lspkg @1.0.0\n").unwrap();
    fs::write(
        pkg.join("ls_test.x"),
        r#"use std.collections
use std.math
use std.text

/// 排序稳定性测试项。
record Tag {
    key: I64
    seq: I64
}

/// 泛型栈（LS9）。
record Stack[T] {
    items: List[T]
}

fn (s: Stack[T]) size() -> I64 {
    return s.items.len()
}

fn (s: Stack[T]) has[T: Eq](item: T) -> Bool {
    return s.items.contains(item)
}

test "LS1 列表方法空/一项/多项" {
    const empty: List[I64] = []
    const one: List[I64] = [7]
    const many: List[I64] = [3, 1, 4, 1, 5, 9, 2]

    // slice
    expect empty.slice(start: 0, end: 5) == []
    expect one.slice(start: -2, end: 10) == [7]
    expect many.slice(start: 2, end: 5) == [4, 1, 5]
    expect many.slice(start: 5, end: 2) == []

    // chunks
    expect empty.chunks(2) == []
    expect one.chunks(3) == [[7]]
    expect many.chunks(3) == [[3, 1, 4], [1, 5, 9], [2]]

    // windows
    expect empty.windows(2) == []
    expect one.windows(2) == []
    expect one.windows(1) == [[7]]
    expect [1, 2, 3, 4].windows(3) == [[1, 2, 3], [2, 3, 4]]

    // unique
    expect empty.unique() == []
    expect one.unique() == [7]
    expect many.unique() == [3, 1, 4, 5, 9, 2]

    // enumerate
    expect empty.enumerate().is_empty()
    const e1 = one.enumerate()
    expect e1.len() == 1 and e1[0].index == 0 and e1[0].value == 7
    const em = ["a", "b"].enumerate()
    expect em[0].index == 0 and em[0].value == "a"
    expect em[1].index == 1 and em[1].value == "b"

    // binary_search
    expect empty.binary_search(1) == none
    expect one.binary_search(7) == some(0)
    expect one.binary_search(6) == none
    const sorted_dup = [1, 2, 2, 2, 5, 9]
    expect sorted_dup.binary_search(2) == some(1)
    expect sorted_dup.binary_search(9) == some(5)
    expect sorted_dup.binary_search(4) == none

    // filter_map
    expect empty.filter_map(|x| some(x)) == []
    expect many.filter_map(|x| match x >= 4 {
        true => some(x * 10)
        false => none
    }) == [40, 50, 90]

    // partition
    const pe = empty.partition(|x| x > 0)
    expect pe.matched == [] and pe.rest == []
    const pm = many.partition(|x| (x % 2) == 0)
    expect pm.matched == [4, 2]
    expect pm.rest == [3, 1, 1, 5, 9]

    // extend & swap
    var xs: List[I64] = []
    xs.extend([])
    expect xs == []
    xs.extend([10])
    xs.extend([20, 30])
    expect xs == [10, 20, 30]
    xs.swap(a: 0, b: 2)
    expect xs == [30, 20, 10]
    xs.swap(a: 1, b: 1)
    expect xs == [30, 20, 10]

    // sorted_with
    expect empty.sorted_with(|a, b| a < b) == []
    expect one.sorted_with(|a, b| a < b) == [7]
    expect many.sorted_with(|a, b| a > b) == [9, 5, 4, 3, 2, 1, 1]
}

test "LS2 sorted_with 一万项对照 sorted 与稳定性" {
    var big: List[I64] = []
    var seed: U64 = 123456789
    for step in 0..10000 {
        const keep_step = step
        set seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407)
        const v: I64 = wrap_to[I64]((seed >> 33) & 0x7FFF)
        if keep_step >= 0 {
            big.push(v)
        }
    }
    const s1 = big.sorted()
    const s2 = big.sorted_with(|a, b| a < b)
    expect s1 == s2

    // 稳定性：相同 key 保持原先后
    var tags: List[Tag] = []
    for i in 0..100 {
        tags.push(Tag { key: i % 7, seq: i })
    }
    const st = tags.sorted_with(|a, b| a.key < b.key)
    expect st.len() == 100
    for i in 1..st.len() {
        expect st[i - 1].key <= st[i].key
        if st[i - 1].key == st[i].key {
            expect st[i - 1].seq < st[i].seq
        }
    }
}

test "LS4 Map entries map_values 与 collections.to_map 重复键" {
    const pairs = [
        collections.pair(left: "first", right: 1),
        collections.pair(left: "second", right: 2),
        collections.pair(left: "first", right: 10),
        collections.pair(left: "third", right: 3),
    ]
    const m = collections.to_map(pairs)
    const es = m.entries()
    expect es.len() == 3
    expect es[0].key == "first" and es[0].value == 10
    expect es[1].key == "second" and es[1].value == 2
    expect es[2].key == "third" and es[2].value == 3

    const doubled = m.map_values(|v| v * 2)
    const des = doubled.entries()
    expect des.len() == 3
    expect des[0].key == "first" and des[0].value == 20
    expect des[1].key == "second" and des[1].value == 4
    expect des[2].key == "third" and des[2].value == 6
}

fn boom_i64(x: I64) -> I64 {
    fail("lambda should not execute: \{x}")
}

fn boom_opt(x: I64) -> Option[I64] {
    fail("lambda should not execute: \{x}")
}

fn boom_res(x: I64) -> Result[I64, String] {
    fail("lambda should not execute: \{x}")
}

fn boom_err(e: String) -> String {
    fail("lambda should not execute: \{e}")
}

test "LS5 Option 和 Result 方法及惰性不执行 lambda" {
    const s: Option[I64] = some(5)
    const n: Option[I64] = none
    expect s.map(|x| x + 1) == some(6)
    expect n.map(|x| boom_i64(x)) == none
    expect s.and_then(|x| some(x * 2)) == some(10)
    expect s.and_then(|x| match x == 5 {
        true => none
        false => some(x)
    }) == none
    expect n.and_then(|x| boom_opt(x)) == none
    expect s.ok_or("missing") == ok(5)
    expect n.ok_or("missing") == err("missing")

    const ro: Result[I64, String] = ok(7)
    const re: Result[I64, String] = err("bad")
    expect ro.map(|x| x + 3) == ok(10)
    expect re.map(|x| boom_i64(x)) == err("bad")
    expect ro.and_then(|x| ok(x * 2)) == ok(14)
    expect re.and_then(|x| boom_res(x)) == err("bad")
    expect ro.map_err(|e| boom_err(e)) == ok(7)
    expect re.map_err(|e| "wrap:\{e}") == err("wrap:bad")
    expect ro.ok() == some(7)
    expect ro.err() == none
    expect re.ok() == none
    expect re.err() == some("bad")
}

test "LS6 Bytes 下标读出 U8" {
    const b = Bytes.of([10, 255, 0, 42])
    expect b[0] == 10
    expect b[1] == 255
    expect b[3] == 42
}

test "LS7 std.text 新增函数支持中文、表情、空串且不切坏字符" {
    // trim_start / trim_end
    expect "  \t你好  \n".trim_start() == "你好  \n"
    expect "  \t你好  \n".trim_end() == "  \t你好"
    expect "".trim_start() == ""
    expect "".trim_end() == ""

    // rfind
    expect text.rfind(s: "你好世界你好", part: "你好") == some(12)
    expect text.rfind(s: "🚀a🚀", part: "🚀") == some(5)
    expect text.rfind(s: "你好", part: "") == some(6)
    expect text.rfind(s: "", part: "x") == none

    // split_once
    const sp = text.split_once(s: "甲:乙:丙", sep: ":")
    expect sp == some(collections.pair(left: "甲", right: "乙:丙"))
    expect text.split_once(s: "🚀", sep: ":") == none
    expect text.split_once(s: "", sep: ":") == none

    // strip_prefix / strip_suffix
    expect text.strip_prefix(s: "🚀火箭", prefix: "🚀") == some("火箭")
    expect text.strip_prefix(s: "🚀火箭", prefix: "火") == none
    expect text.strip_suffix(s: "火箭🎉", suffix: "🎉") == some("火箭")
    expect text.strip_suffix(s: "", suffix: "a") == none

    // words / wrap_lines
    expect text.words("  你好   世界\t🚀 \n ") == ["你好", "世界", "🚀"]
    expect text.words("") == []
    expect text.wrap_lines(s: "ab cd ef", width: 5) == ["ab cd", "ef"]
    expect text.wrap_lines(s: "你好 世界", width: 3) == ["你好", "世界"]
    expect text.wrap_lines(s: "一二三四 五", width: 2) == ["一二三四", "五"]

    // title / reverse
    expect text.title("hello WORLD") == "Hello World"
    expect text.title("") == ""
    expect text.reverse("a你🚀b") == "b🚀你a"
    expect text.reverse("") == ""

    // thousands / pad_left / pad_right
    expect text.thousands("-1234567.5") == "-1,234,567.5"
    expect text.thousands("999") == "999"
    expect text.thousands("") == ""
    expect text.pad_left(s: "你好", width: 4, fill: '0') == "00你好"
    expect text.pad_right(s: "🚀", width: 3, fill: '.') == "🚀.."
    expect text.pad_left(s: "你好世界", width: 2, fill: '0') == "你好世界"
}

test "LS8 parse_base 和 to_base 往返含 I64 最小值" {
    expect text.hex(255) == "ff"
    expect text.hex(-255) == "-ff"
    for base in [2, 8, 10, 16, 36] {
        for v in [0, 1, -1, 42, -987654, math.max_i64, math.min_i64] {
            const s = text.to_base(n: v, base: base)
            expect text.parse_base(s: s, base: base) == ok(v)
        }
    }
    expect text.parse_base(s: "+FF", base: 16) == ok(255)
    expect text.parse_base(s: "9223372036854775808", base: 10) == err(text.NumErr.out_of_range)
    expect text.parse_base(s: "-9223372036854775809", base: 10) == err(text.NumErr.out_of_range)
    expect text.parse_base(s: "", base: 16) == err(text.NumErr.empty)
    expect text.parse_base(s: "0x10", base: 16) == err(text.NumErr.invalid)
}

test "LS9 泛型接收者方法追加约束" {
    const s = Stack { items: [1, 2, 3] }
    expect s.size() == 3
    expect s.has(2)
    expect not s.has(9)
}
"#,
    )
    .unwrap();
    assert_x_test_all_pass(&pkg, 8);

    // --- LS1 & LS6 & LS8 运行时断线检查 ---
    let fault_pkg = dir.join("ls_faults");
    fs::create_dir_all(&fault_pkg).unwrap();
    fs::write(fault_pkg.join("x.pack"), "pack lsfaults @1.0.0\n").unwrap();
    fs::write(
        fault_pkg.join("ls_faults_test.x"),
        r#"use std.text

test "LS1 chunks(0) 断线" {
    const r = [1, 2].chunks(0)
    expect r.len() == 0
}

test "LS1 windows(0) 断线" {
    const r = [1, 2].windows(0)
    expect r.len() == 0
}

test "LS1 swap 越界断线" {
    var xs = [1, 2]
    xs.swap(a: 0, b: 2)
    expect xs.len() == 2
}

test "LS6 Bytes 下标越界断线" {
    const b = Bytes.of([1, 2])
    const v = b[2]
    expect v == 0
}

test "LS8 to_base 非法进制断线" {
    const s = text.to_base(n: 10, base: 37)
    expect s == ""
}
"#,
    )
    .unwrap();
    let (code, lines, stdout, stderr) = run_x_test_json(&fault_pkg);
    assert_eq!(code, Some(1), "LS 断线用例应退出 1:\nstdout={stdout}\nstderr={stderr}");
    let case_lines: Vec<&Value> = lines.iter().filter(|v| v.get("test").is_some()).collect();
    assert_eq!(case_lines.len(), 5);
    for c in &case_lines {
        assert_eq!(c["status"], "fail", "应断线失败: {c}");
        assert_eq!(c["reason"], "fail", "reason 应为 fail: {c}");
    }

    // --- LS3: 线字段方法（不写 copy 报 X0710；写了 copy 反复执行内容不乱且内存不一直涨） ---
    let check_dir = dir.join("ls_check");
    fs::create_dir_all(&check_dir).unwrap();

    let d_ls3 = check_single_source(
        &check_dir,
        "ls3_no_copy.x",
        r#"/// 测试线。
strand Hold @1 {
    var names: List[String] = []

    /// 追加。
    tool add(more: List[String]) {
        names.extend(more)
    }
}
"#,
    );
    assert!(
        d_ls3.iter().any(|(_, c, _, _)| c == "X0710"),
        "LS3 线字段 extend 存文字不写 copy 应报 X0710: {d_ls3:?}"
    );

    let ls3_pkg = dir.join("ls3_strand");
    fs::create_dir_all(&ls3_pkg).unwrap();
    fs::write(ls3_pkg.join("x.pack"), "pack ls3strand @1.0.0\n").unwrap();
    fs::write(
        ls3_pkg.join("main.x"),
        r#"/// 项。
pub record Item {
    label: String
    nums: List[I64]
}

/// 线字段方法与内存稳定性测试。
strand FieldBench @1 {
    var words: List[String] = []
    var lists: List[List[I64]] = []
    var items: List[Item] = []

    /// 一轮写入并整理，返回当前摘要长度。
    tool cycle(prefix: String) -> I64 {
        words.extend(copy(["\{prefix}-b", "\{prefix}-a", "\{prefix}-b"]))
        words.swap(a: 0, b: 1)
        const u = words.unique().sorted_with(|a, b| a < b)
        set words = copy(u.slice(start: 0, end: 2))

        lists.extend(copy([[1, 2], [3, 4]]))
        set lists = copy(lists.slice(start: 0, end: 2))

        items.extend(copy([Item { label: prefix, nums: [10, 20] }]))
        set items = copy(items.slice(start: 0, end: 1))

        return words.len() + lists.len() + items.len()
    }

    /// 读出当前内容检查不乱。
    tool snapshot() -> List[String] {
        return words
    }
}
"#,
    )
    .unwrap();
    let ls3_out = dir.join("ls3_out");
    build_x(&ls3_pkg, &ls3_out);
    let rt = Runtime::new().unwrap();
    let id = rt.weave(&ls3_out.join("ls3strand.FieldBench.xs")).unwrap();
    assert_eq!(rt.state(id), Some(State::Active));
    let tools = Tools::bind(&rt, id).unwrap();
    let mut after_warmup = 0usize;
    for i in 0..200 {
        let arg = format!("{{\"prefix\":\"round{i}\"}}");
        let resp = tools.call("cycle", &arg, Some(Duration::from_secs(5))).unwrap();
        let val = match resp {
            Response::Value(v) => v,
            Response::Draft(_) => panic!("unexpected draft"),
        };
        assert_eq!(val, Value::from(5), "round {i} 摘要长度应始终为 5");
        if i == 20 {
            after_warmup = rt.live_region_bytes();
        }
    }
    let after_200 = rt.live_region_bytes();
    assert!(
        after_200 <= after_warmup + 64 * 1024,
        "LS3 反复执行后 live_region_bytes 不应一直涨: warmup={after_warmup}, after_200={after_200}"
    );
    let snap = match tools.call("snapshot", "{}", Some(Duration::from_secs(5))).unwrap() {
        Response::Value(v) => v,
        Response::Draft(_) => panic!("unexpected draft"),
    };
    assert_eq!(snap.as_array().map(|a| a.len()), Some(2), "内容应完整且保持 2 项: {snap}");
    drop(tools);
    rt.unweave_all();

    // --- LS6: const Bytes 写入报 X0712（var b 的 set b[0] = 9 见独立缺陷用例 r14_f_a_011_ls6_set_bytes_index_x0712） ---
    let d_ls6_const = check_single_source(
        &check_dir,
        "ls6_set_const_bytes.x",
        "fn f() {\n    const b = Bytes.of([1, 2])\n    set b[0] = 9\n}\n",
    );
    assert!(
        d_ls6_const.iter().any(|(_, c, _, _)| c == "X0712"),
        "LS6 const Bytes set b[0] = 9 应报 X0712: {d_ls6_const:?}"
    );

    // --- LS9: 不满足约束时报 X0360，其他方法照常用 ---
    let d_ls9 = check_single_source(
        &check_dir,
        "ls9_x0360.x",
        r#"record Stack[T] {
    items: List[T]
}
fn (s: Stack[T]) size() -> I64 {
    return s.items.len()
}
fn (s: Stack[T]) has[T: Eq](item: T) -> Bool {
    return s.items.contains(item)
}
fn ok_other[U](s: Stack[U]) -> I64 {
    return s.size()
}
fn bad_eq[U](s: Stack[U], x: U) -> Bool {
    return s.has(x)
}
"#,
    );
    assert!(
        d_ls9.iter().any(|(_, c, line, _)| c == "X0360" && *line == 14),
        "LS9 对未满足 Eq 约束的类型调用 has 应在行 14 报 X0360: {d_ls9:?}"
    );
    assert!(
        !d_ls9.iter().any(|(_, _, line, _)| *line == 11),
        "LS9 其他方法 size() 应照常可用: {d_ls9:?}"
    );

    // --- LS10: use std.methods 与给 String 加方法都报错 ---
    let d_ls10_use = check_single_source(
        &check_dir,
        "ls10_use_methods.x",
        "use std.methods\nfn f() -> I64 {\n    return 1\n}\n",
    );
    assert!(
        d_ls10_use.iter().any(|(s, _, _, _)| s == "error"),
        "LS10 use std.methods 应报错: {d_ls10_use:?}"
    );

    let d_ls10_ext = check_single_source(
        &check_dir,
        "ls10_ext_string.x",
        "fn (s: String) shout() -> String {\n    return s.upper()\n}\n",
    );
    assert!(
        d_ls10_ext.iter().any(|(_, c, _, _)| c == "X0140"),
        "LS10 在自己模块里给 String 加方法应报 X0140: {d_ls10_ext:?}"
    );

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// LD1–LD5: 大整数和十进制小数
// ============================================================================

#[test]
fn r14_ld1_to_ld5_bigint_and_decimal() {
    let dir = temp_dir("ld");

    let pkg = dir.join("ld_pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack ldpkg @1.0.0\n").unwrap();
    fs::write(
        pkg.join("ld_test.x"),
        r#"use std.bigint
use std.decimal
use std.math
use std.text

test "LD1 BigInt 正负、多位数到上百位运算与 GCD" {
    // 基础正负与 1 位
    const a = bigint.of(7)
    const b = bigint.of(-3)
    expect a.add(b).text() == "4"
    expect a.sub(b).text() == "10"
    expect a.mul(b).text() == "-21"
    expect a.div(b).text() == "-2"
    expect a.rem(b).text() == "1"
    const neg7 = bigint.of(-7)
    expect neg7.div(bigint.of(3)).text() == "-2"
    expect neg7.rem(bigint.of(3)).text() == "-1"
    expect neg7.div(b).text() == "2"
    expect neg7.rem(b).text() == "-1"

    // 50 位大数（参考值已用高精度整数精确算好）
    const big1 = bigint.parse("12345678901234567890123456789012345678901234567890")?
    const big2 = bigint.parse("9876543210987654321098765432109876543210987654321")?
    expect big1.add(big2).text() == "22222222112222222211222222221122222222112222222211"
    expect big1.sub(big2).text() == "2469135690246913569024691356902469135690246913569"
    expect big2.sub(big1).text() == "-2469135690246913569024691356902469135690246913569"

    const prod = big1.mul(big2)
    const dv = prod.div_rem(big2)
    expect dv.quotient == big1
    expect dv.remainder.is_zero()

    const q1 = big1.div_rem(big2)
    expect q1.quotient.text() == "1"
    expect q1.remainder.text() == "2469135690246913569024691356902469135690246913569"

    // 超过 200 位：2^700
    const p2_100 = bigint.of(2).pow(100)
    expect p2_100.text() == "1267650600228229401496703205376"
    const p2_700 = bigint.of(2).pow(700)
    expect p2_700.text().len() == 211
    expect p2_700.div(p2_100) == bigint.of(2).pow(600)

    // 乘法对照 2^100 * 5^100 == 10^100
    const ten100 = bigint.of(2).pow(100).mul(bigint.of(5).pow(100))
    expect ten100 == bigint.of(10).pow(100)

    // gcd（正负和 0）
    expect bigint.of(48).gcd(bigint.of(-18)).text() == "6"
    expect bigint.of(0).gcd(bigint.of(-42)).text() == "42"
    expect bigint.of(0).gcd(bigint.of(0)).text() == "0"
    const g1 = bigint.parse("123456789012345678901234567890")?
    const g2 = bigint.parse("987654321098765432109876543210")?
    expect g1.gcd(g2).text() == "9000000000900000000090"

    // pow_mod
    expect bigint.of(3).pow_mod(power: bigint.of(200), modulus: bigint.of(13)).text() == "9"
    expect bigint.of(-3).pow_mod(power: bigint.of(3), modulus: bigint.of(10)).text() == "3"
}

test "LD2 BigInt 与 I64 互换及边界" {
    expect bigint.of(0).to_i64() == some(0)
    expect bigint.of(math.max_i64).to_i64() == some(math.max_i64)
    expect bigint.of(math.min_i64).to_i64() == some(math.min_i64)
    expect bigint.parse("9223372036854775807")?.to_i64() == some(math.max_i64)
    expect bigint.parse("-9223372036854775808")?.to_i64() == some(math.min_i64)
    // 刚刚放不下
    expect bigint.parse("9223372036854775808")?.to_i64() == none
    expect bigint.parse("-9223372036854775809")?.to_i64() == none
}

test "LD3 Decimal 四则运算与三种取整及负 digits" {
    const d01 = decimal.parse("0.1")?
    const d02 = decimal.parse("0.2")?
    const d03 = decimal.parse("0.3")?
    expect d01.add(d02) == d03
    expect decimal.of_float(0.1) == some(d01)
    expect decimal.of_float(0.0 / 0.0) == none
    expect decimal.of_float(1.0 / 0.0) == none

    const a = decimal.parse("12.345")?
    const b = decimal.parse("0.655")?
    expect a.add(b) == decimal.of(13)
    expect a.sub(b) == decimal.parse("11.69")?
    expect decimal.parse("1.5")?.mul(decimal.parse("-2.4")?) == decimal.parse("-3.6")?
    expect decimal.of(1).div(other: decimal.of(3), digits: 4) == decimal.parse("0.3333")?
    expect decimal.of(2).div(other: decimal.of(3), digits: 4) == decimal.parse("0.6667")?

    // 正好一半：round（远离 0）、round_even（取偶数）、trunc（截断）
    expect decimal.parse("2.5")?.round(0) == decimal.of(3)
    expect decimal.parse("3.5")?.round(0) == decimal.of(4)
    expect decimal.parse("-2.5")?.round(0) == decimal.of(-3)
    expect decimal.parse("-3.5")?.round(0) == decimal.of(-4)

    expect decimal.parse("2.5")?.round_even(0) == decimal.of(2)
    expect decimal.parse("3.5")?.round_even(0) == decimal.of(4)
    expect decimal.parse("-2.5")?.round_even(0) == decimal.of(-2)
    expect decimal.parse("-3.5")?.round_even(0) == decimal.of(-4)

    expect decimal.parse("2.9")?.trunc(0) == decimal.of(2)
    expect decimal.parse("-2.9")?.trunc(0) == decimal.of(-2)

    // 负 digits（十位、百位）
    expect decimal.parse("125")?.round(-1) == decimal.of(130)
    expect decimal.parse("125")?.round_even(-1) == decimal.of(120)
    expect decimal.parse("135")?.round_even(-1) == decimal.of(140)
    expect decimal.parse("129")?.trunc(-1) == decimal.of(120)
    expect decimal.parse("-125")?.round(-1) == decimal.of(-130)
    expect decimal.parse("-125")?.round_even(-1) == decimal.of(-120)
    expect decimal.parse("-129")?.trunc(-1) == decimal.of(-120)
}

test "LD4 Decimal 尾零相等、-0.00 与 text/fixed" {
    const a = decimal.parse("1.50")?
    const b = decimal.parse("1.5")?
    expect a == b
    expect a.text() == "1.5"
    expect a.fixed(2) == "1.50"
    expect a.fixed(0) == "2"

    const nz = decimal.parse("-0.00")?
    expect nz == decimal.of(0)
    expect not nz.is_negative()
    expect nz.text() == "0"
    expect nz.fixed(2) == "0.00"
}

test "LD5 非法写法、超大指数与空串错误码" {
    expect bigint.parse("") == err(text.NumErr.empty)
    expect bigint.parse("+") == err(text.NumErr.invalid)
    expect bigint.parse("1_000") == err(text.NumErr.invalid)
    expect bigint.parse(" 12") == err(text.NumErr.invalid)

    expect decimal.parse("") == err(text.NumErr.empty)
    expect decimal.parse(".5") == err(text.NumErr.invalid)
    expect decimal.parse("5.") == err(text.NumErr.invalid)
    expect decimal.parse("1.2.3") == err(text.NumErr.invalid)
    expect decimal.parse("1e") == err(text.NumErr.invalid)
    expect decimal.parse("1e10001") == err(text.NumErr.out_of_range)
    expect decimal.parse("1e-10001") == err(text.NumErr.out_of_range)
}
"#,
    )
    .unwrap();
    assert_x_test_all_pass(&pkg, 5);

    // --- LD5 除以 0 断线 ---
    let fault_pkg = dir.join("ld_faults");
    fs::create_dir_all(&fault_pkg).unwrap();
    fs::write(fault_pkg.join("x.pack"), "pack ldfaults @1.0.0\n").unwrap();
    fs::write(
        fault_pkg.join("ld_faults_test.x"),
        r#"use std.bigint
use std.decimal

test "LD5 BigInt 除以 0 断线" {
    const r = bigint.of(10).div(bigint.of(0))
    expect r.is_zero()
}

test "LD5 Decimal 除以 0 断线" {
    const r = decimal.of(10).div(other: decimal.of(0), digits: 2)
    expect r.is_zero()
}
"#,
    )
    .unwrap();
    let (code, lines, stdout, stderr) = run_x_test_json(&fault_pkg);
    assert_eq!(code, Some(1), "LD5 除以 0 应断线失败:\nstdout={stdout}\nstderr={stderr}");
    let case_lines: Vec<&Value> = lines.iter().filter(|v| v.get("test").is_some()).collect();
    assert_eq!(case_lines.len(), 2);
    for c in &case_lines {
        assert_eq!(c["status"], "fail");
        assert_eq!(c["reason"], "fail");
    }

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// LA1–LA7: 命令行参数、终端文字与 FakeTerminal
// ============================================================================

#[test]
fn r14_la1_to_la7_args_cli_and_fake_terminal() {
    let dir = temp_dir("la");

    let pkg = dir.join("la_pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack lapkg @1.0.0\n").unwrap();
    fs::write(
        pkg.join("la_test.x"),
        r#"use std.args
use std.cli
use std.testing
use std.text

/// 命令行测试用线：测 FakeTerminal 的 read / read_line / print / print_error / write / is_terminal。
strand TermEcho @1 {
    need term: cli.Terminal@1

    /// 读取并回显测试。
    tool run_mixed() -> List[String] {
        var out: List[String] = []
        const is_t = term.is_terminal()
        if is_t {
            term.print("TTY:")
        } else {
            term.print("PIPE:")
        }
        // 先 read 2 字节，再 read_line 读剩余行，再读后续行
        const head = term.read(2)
        out.push(text.decode_lossy(head))
        while true {
            const line = term.read_line() else {
                break
            }
            out.push(line)
        }
        term.write(Bytes.of([65, 66]))
        term.print_error("warn!")
        return out
    }
}

test "LA1 各种选项与位置参数写法" {
    const cmd = args.command(
        name: "tool",
        about: "demo",
        args: [
            args.value(name: "name", about: "user name").short('n'),
            args.flag(name: "alpha", about: "a").short('a'),
            args.flag(name: "beta", about: "b").short('b'),
            args.flag(name: "verbose", about: "v").short('v').many(),
            args.number(name: "limit", about: "limit"),
            args.input(name: "items", about: "items").many(),
        ],
    )

    // --name v, -abc 风格（a、b 是开关，n 是值）, -vvv, --limit -5, -- 后面全位置参数
    const p1 = cmd.parse(["--name", "alice", "-ab", "-vvv", "--limit", "-5", "-", "-5", "--", "--name", "-a"])?
    expect p1.get("name") == some("alice")
    expect p1.has("alpha") and p1.has("beta")
    expect p1.count("verbose") == 3
    expect p1.number("limit") == some(-5)
    expect p1.all("items") == ["-", "-5", "--name", "-a"]

    // --name=v
    const p2 = cmd.parse(["--name=bob"])?
    expect p2.get("name") == some("bob")

    // -nv 与 -n v 以及 -abnval（连写最后一个要值）
    const p3 = cmd.parse(["-ncharlie"])?
    expect p3.get("name") == some("charlie")
    const p4 = cmd.parse(["-n", "dave"])?
    expect p4.get("name") == some("dave")
    const p5 = cmd.parse(["-abneve"])?
    expect p5.has("alpha") and p5.has("beta") and p5.get("name") == some("eve")
}

test "LA2 各类错误参数返回 code 2 并给出说明与建议" {
    const sub = args.command(name: "deploy", about: "deploy app", args: [])
    const cmd = args.command(
        name: "app",
        about: "demo",
        args: [
            args.flag(name: "verbose", about: "v"),
            args.value(name: "output", about: "out"),
            args.number(name: "count", about: "cnt"),
            args.input(name: "src", about: "source").required(),
        ],
    ).with([sub])

    // 未声明选项且名字相近 -> 给建议
    match cmd.parse(["--verbos", "file"]) {
        err(stop) => {
            expect stop.code == 2
            expect stop.message.contains("verbose")
        }
        ok(_) => {
            expect false
        }
    }
    // 缺值
    match cmd.parse(["--output"]) {
        err(stop) => {
            expect stop.code == 2 and not stop.message.is_empty()
        }
        ok(_) => {
            expect false
        }
    }
    // 不该有值
    match cmd.parse(["--verbose=yes", "file"]) {
        err(stop) => {
            expect stop.code == 2 and not stop.message.is_empty()
        }
        ok(_) => {
            expect false
        }
    }
    // 重复非 many 选项
    match cmd.parse(["--output", "a", "--output", "b", "file"]) {
        err(stop) => {
            expect stop.code == 2 and not stop.message.is_empty()
        }
        ok(_) => {
            expect false
        }
    }
    // 不是整数
    match cmd.parse(["--count", "abc", "file"]) {
        err(stop) => {
            expect stop.code == 2 and not stop.message.is_empty()
        }
        ok(_) => {
            expect false
        }
    }
    // 缺少必需位置参数
    match cmd.parse([]) {
        err(stop) => {
            expect stop.code == 2 and not stop.message.is_empty()
        }
        ok(_) => {
            expect false
        }
    }
    // 多出位置参数
    const no_sub = args.command(
        name: "one",
        about: "one",
        args: [args.input(name: "src", about: "src").required()],
    )
    match no_sub.parse(["a", "b"]) {
        err(stop) => {
            expect stop.code == 2 and not stop.message.is_empty()
        }
        ok(_) => {
            expect false
        }
    }
    // 写错子命令且相近 -> 建议 deploy
    const sub_only = args.command(name: "cli", about: "cli", args: []).with([sub])
    match sub_only.parse(["deploi"]) {
        err(stop) => {
            expect stop.code == 2
            expect stop.message.contains("deploy")
        }
        ok(_) => {
            expect false
        }
    }
}

test "LA3 --help -h --version 与自定义同名选项优先" {
    const cmd = args.command(name: "mycli", about: "desc", args: []).version("1.2.3")
    match cmd.parse(["--help"]) {
        err(stop) => {
            expect stop.code == 0 and stop.message.contains("mycli")
        }
        ok(_) => {
            expect false
        }
    }
    match cmd.parse(["-h"]) {
        err(stop) => {
            expect stop.code == 0 and stop.message.contains("mycli")
        }
        ok(_) => {
            expect false
        }
    }
    match cmd.parse(["--version"]) {
        err(stop) => {
            expect stop.code == 0 and stop.message.contains("1.2.3")
        }
        ok(_) => {
            expect false
        }
    }

    // 自己声明 help 和 version 时优先
    const custom = args.command(
        name: "mycli",
        about: "desc",
        args: [
            args.flag(name: "help", about: "my help").short('h'),
            args.value(name: "version", about: "my version"),
        ],
    ).version("1.2.3")
    const p = custom.parse(["--help", "--version", "custom-v"])?
    expect p.has("help")
    expect p.get("version") == some("custom-v")
}

test "LA4 嵌套子命令与外层选项" {
    const add_cmd = args.command(
        name: "add",
        about: "add remote",
        args: [
            args.input(name: "name", about: "n").required(),
            args.input(name: "url", about: "u").required(),
        ],
    )
    const remote_cmd = args.command(name: "remote", about: "remotes", args: []).with([add_cmd])
    const root = args.command(
        name: "gitx",
        about: "root",
        args: [args.value(name: "dir", about: "repo dir").short('C')],
    ).with([remote_cmd])

    const p = root.parse(["-C", "/repo", "remote", "add", "origin", "https://example.com"])?
    expect p.command == "remote add"
    expect p.get("dir") == some("/repo")
    expect p.get("name") == some("origin")
    expect p.get("url") == some("https://example.com")
}

test "LA5 many 位置参数后面还有别的位置参数" {
    const cp_cmd = args.command(
        name: "cp",
        about: "copy",
        args: [
            args.input(name: "sources", about: "src").many().required(),
            args.input(name: "dest", about: "dst").required(),
        ],
    )
    const p = cp_cmd.parse(["a.txt", "b.txt", "c.txt", "out_dir"])?
    expect p.all("sources") == ["a.txt", "b.txt", "c.txt"]
    expect p.get("dest") == some("out_dir")
}

test "LA6 cli.paint cli.bar cli.cells cli.table" {
    // paint on=false 无控制字符；on=true 带 ANSI
    const plain = cli.paint(s: "hello", style: cli.Style.red, on: false)
    expect plain == "hello"
    expect not plain.contains("\u{1b}")
    const colored = cli.paint(s: "hello", style: cli.Style.red, on: true)
    expect colored.contains("\u{1b}[31m") and colored.contains("hello")

    // bar 边界不断线
    expect cli.bar(done: -5, total: 100, width: 10).ends_with("  0%")
    expect cli.bar(done: 150, total: 100, width: 10).ends_with("100%")
    expect cli.bar(done: 0, total: 0, width: 10).ends_with("100%")
    expect cli.bar(done: 5, total: -3, width: 10).ends_with("100%")
    expect cli.bar(done: 50, total: 100, width: -5) == "[]  50%"
    expect cli.bar(done: 500_000_000_000_000, total: 1_000_000_000_000_000, width: 10).ends_with(" 50%")

    // cells 与 table（中文 + 表情 + 各行长短不一）
    expect cli.cells("ab") == 2
    expect cli.cells("中文") == 4
    const tbl = cli.table([
        ["名称", "状态", "备注"],
        ["a", "完成"],
        ["项目🚀", "ok", "123"],
    ])
    const rows = text.lines(tbl)
    expect rows.len() == 3
    // 核对第一列各行按显示宽度对齐（每行第二列起点相同）
    const c0_r0 = text.split_once(s: rows[0], sep: "状态")
    const c0_r1 = text.split_once(s: rows[1], sep: "完成")
    const c0_r2 = text.split_once(s: rows[2], sep: "ok")
    match c0_r0 {
        some(p0) => match c0_r1 {
            some(p1) => match c0_r2 {
                some(p2) => {
                    expect cli.cells(p0.left) == cli.cells(p1.left)
                    expect cli.cells(p1.left) == cli.cells(p2.left)
                }
                none => {
                    expect false
                }
            }
            none => {
                expect false
            }
        }
        none => {
            expect false
        }
    }
}

test "LA7 FakeTerminal 多次输入 CRLF 末尾无换行 混用 read 和 read_line" {
    const t = weave testing.FakeTerminal
    t.type_in("hi")
    t.type_in(" world\r\nsecond\nlast_no_nl")
    const app = weave TermEcho
    const got = app.run_mixed()
    expect got == ["hi", " world", "second", "last_no_nl"]
    expect t.output() == "PIPE:AB"
    expect t.output_bytes() == "PIPE:AB".bytes()
    expect t.errors() == "warn!"
}

test "LA7 FakeTerminal be_terminal 标记为终端" {
    const t2 = weave testing.FakeTerminal
    t2.be_terminal()
    const app2 = weave TermEcho
    const got2 = app2.run_mixed()
    expect got2 == [""]
    expect t2.output() == "TTY:AB"
}
"#,
    )
    .unwrap();
    assert_x_test_all_pass(&pkg, 8);

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// 已知产品缺陷独立用例（详见 tests/tester_a/FINDINGS.md）
// ============================================================================

/// F-A-011 (LS6): `var b = Bytes.of([1, 2]); set b[0] = 9` 应在检查期报 X0712。
#[test]
fn r14_f_a_011_ls6_set_bytes_index_x0712() {
    let dir = temp_dir("fa011");
    let diags = check_single_source(
        &dir,
        "set_var_bytes.x",
        "fn f() {\n    var b = Bytes.of([1, 2])\n    set b[0] = 9\n}\n",
    );
    let _ = fs::remove_dir_all(&dir);
    assert!(
        diags.iter().any(|(_, c, _, _)| c == "X0712"),
        "F-A-011: var Bytes 上 `set b[0] = 9` 应报 X0712，实际={diags:?}"
    );
}

/// F-A-013 (LB3): grammar.md 6.5 规定 `移位类 << >>` 属同一类，同串连写 `a << 1 >> 1` 不应报 X0301。
#[test]
fn r14_f_a_013_lb3_shift_class_chain() {
    let dir = temp_dir("fa013");
    let diags = check_single_source(
        &dir,
        "shift_chain.x",
        "fn f(a: I64) -> I64 {\n    return a << 1 >> 1\n}\n",
    );
    let _ = fs::remove_dir_all(&dir);
    assert!(
        diags.is_empty(),
        "F-A-013: 按 grammar.md 6.5 `移位类 << >>` 同属一类，a << 1 >> 1 不应报 X0301，实际={diags:?}"
    );
}

// ============================================================================
// R15 lang-01: wrap 改名 wrap_to 验收（A1–A4）
// ============================================================================

#[test]
fn r15_lang01_wrap_to_rename_and_diagnostics() {
    let dir = temp_dir("lang01");

    // A1 & A2: 函数、工具、带等待的循环里用 wrap_to；自定义 fn wrap 正常检查与运行
    let pkg = dir.join("lang01_pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack lang01pkg @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"fn wrap(s: String) -> String {
    return s
}

fn via_fn() -> String {
    const a = wrap_to[U8](300)
    const b = wrap_to[I8](200)
    const neg: I32 = -1
    const c = wrap_to[I64](neg)
    return "\{a},\{b},\{c}"
}

/// 测试线。
strand Demo @1 {
    /// 工具与等待循环中调用 wrap_to 及自定义 wrap。
    tool run_all() -> String {
        const direct_a = wrap_to[U8](300)
        const direct_b = wrap_to[I8](200)
        const neg: I32 = -1
        const direct_c = wrap_to[I64](neg)
        var last = ""
        for i in 0..2 {
            wait 1ms
            const la = wrap_to[U8](300)
            const lb = wrap_to[I8](200)
            const lc = wrap_to[I64](neg)
            set last = "\{i}:\{la},\{lb},\{lc}"
        }
        const ok_str = wrap("OK")
        return "\{via_fn()}/\{direct_a},\{direct_b},\{direct_c}/\{ok_str}/\{last}"
    }
}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("main_test.x"),
        r#"test "lang-01 A1 A2 wrap_to 与自定义 wrap" {
    const d = weave Demo
    expect d.run_all() == "44,-56,-1/44,-56,-1/OK/1:44,-56,-1"
    expect wrap("hello") == "hello"
}
"#,
    )
    .unwrap();
    assert_x_test_all_pass(&pkg, 1);

    // A3: 没有自定义 wrap 时调用 wrap[U8](3) -> X0170，hint 给出 wrap_to
    let p_a3 = dir.join("a3_missing_wrap.x");
    fs::write(&p_a3, "fn f() -> U8 {\n    return wrap[U8](3)\n}\n").unwrap();
    let rep_a3 = x_sema::check_paths(&[p_a3.to_str().unwrap()]).unwrap();
    assert!(
        rep_a3.diags.iter().any(|fd| {
            fd.diag.code == "X0170"
                && fd.diag.hint.as_deref().unwrap_or("").contains("wrap_to")
        }),
        "lang-01 A3 应报 X0170 且提示 wrap_to: {:?}",
        rep_a3.diags
    );

    // A4: wrap_to[U8](1.5) -> X0320（消息含 wrap_to）；wrap_to(3) -> X0323（消息含 wrap_to）
    let p_a4 = dir.join("a4_bad_types.x");
    fs::write(
        &p_a4,
        "fn f() -> U8 {\n    const a = wrap_to[U8](1.5)\n    const b = wrap_to(3)\n    if b == 0 {\n        return a\n    }\n    return a\n}\n",
    )
    .unwrap();
    let rep_a4 = x_sema::check_paths(&[p_a4.to_str().unwrap()]).unwrap();
    assert!(
        rep_a4
            .diags
            .iter()
            .any(|fd| fd.diag.code == "X0320" && fd.diag.message.contains("wrap_to")),
        "lang-01 A4 wrap_to[U8](1.5) 应报 X0320 且含 wrap_to: {:?}",
        rep_a4.diags
    );
    assert!(
        rep_a4
            .diags
            .iter()
            .any(|fd| fd.diag.code == "X0323" && fd.diag.message.contains("wrap_to")),
        "lang-01 A4 wrap_to(3) 应报 X0323 且含 wrap_to: {:?}",
        rep_a4.diags
    );

    let _ = fs::remove_dir_all(&dir);
}
