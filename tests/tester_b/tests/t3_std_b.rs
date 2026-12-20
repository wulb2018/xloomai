//! T3 C4–C6 与 TN1–TN5 端到端测试（Windows x64 MSVC）：std.text、std.collections、std.math、std.time 与 14 个原生函数。
#![cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]

use serde_json::{Value, json};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};
use x_agent::{Response, Tools};
use x_runtime::{Runtime, State};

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
    let p = std::env::temp_dir().join(format!("x_tester_b_t3_{}_{}", name, std::process::id()));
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

// --- C4: std.text 端到端 ---

#[test]
fn t3_c4_std_text_e2e() {
    let dir = temp_dir("c4_text");
    let src = dir.join("c4_text.x");
    fs::write(
        &src,
        r#"use std.text

/// std.text 端到端测试线。
strand TextDemo @1 {
    /// 解析整数。
    tool p_int(s: String) -> Result[I64, text.NumErr] {
        return text.parse_int(s)
    }
    /// 拼接列表。
    tool do_join(parts: List[String], sep: String) -> String {
        return text.join(parts: parts, sep: sep)
    }
    /// 重复字符串。
    tool do_repeat(s: String, n: I64) -> String {
        return text.repeat(s: s, times: n)
    }
    /// 全部替换。
    tool do_replace(s: String, old: String, new_s: String) -> String {
        return text.replace(s: s, old: old, new: new_s)
    }
    /// 字节偏移查找。
    tool do_find(s: String, part: String) -> Option[I64] {
        return text.find(s: s, part: part)
    }
    /// 切分行。
    tool do_lines(s: String) -> List[String] {
        return text.lines(s)
    }
    /// 按字符切片。
    tool do_slice(s: String, start: I64, end: I64) -> String {
        return text.slice(s: s, start: start, end: end)
    }
    /// 字符列表转字符串。
    tool do_from_chars(cs: List[Char]) -> String {
        return text.from_chars(cs)
    }
    /// 字符转码点。
    tool do_code(c: Char) -> U32 {
        return text.code(c)
    }
    /// 码点转字符。
    tool do_from_code(n: U32) -> Option[Char] {
        return text.from_code(n)
    }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build_x(&src, &out, &[]);

    let rt = Runtime::new().unwrap();
    let id = rt.weave(&out.join("c4_text.TextDemo.xs")).unwrap();
    let tools = Tools::bind(&rt, id).unwrap();

    // parse_int
    assert_eq!(call_val(&tools, "p_int", json!({"s": "42"})), json!({"ok": 42}));
    assert_eq!(call_val(&tools, "p_int", json!({"s": "+42"})), json!({"ok": 42}));
    assert_eq!(call_val(&tools, "p_int", json!({"s": "-99"})), json!({"ok": -99}));
    assert_eq!(call_val(&tools, "p_int", json!({"s": "9223372036854775807"})), json!({"ok": i64::MAX}));
    assert_eq!(call_val(&tools, "p_int", json!({"s": "-9223372036854775808"})), json!({"ok": i64::MIN}));
    assert_eq!(call_val(&tools, "p_int", json!({"s": "9223372036854775808"})), json!({"err": "out_of_range"}));
    assert_eq!(call_val(&tools, "p_int", json!({"s": "-9223372036854775809"})), json!({"err": "out_of_range"}));
    assert_eq!(call_val(&tools, "p_int", json!({"s": ""})), json!({"err": "empty"}));
    for bad in ["+", "-", "1 2", "1_000", "１２", " 1"] {
        assert_eq!(call_val(&tools, "p_int", json!({"s": bad})), json!({"err": "invalid"}), "bad={bad:?}");
    }

    // join
    assert_eq!(call_val(&tools, "do_join", json!({"parts": [], "sep": ","})), json!(""));
    assert_eq!(call_val(&tools, "do_join", json!({"parts": ["a"], "sep": ","})), json!("a"));
    assert_eq!(call_val(&tools, "do_join", json!({"parts": ["a", "b", "c"], "sep": "-"})), json!("a-b-c"));
    assert_eq!(call_val(&tools, "do_join", json!({"parts": ["a", "b"], "sep": ""})), json!("ab"));

    // repeat
    assert_eq!(call_val(&tools, "do_repeat", json!({"s": "ab", "n": 0})), json!(""));
    assert_eq!(call_val(&tools, "do_repeat", json!({"s": "ab", "n": -2})), json!(""));
    assert_eq!(call_val(&tools, "do_repeat", json!({"s": "ab", "n": 3})), json!("ababab"));

    // replace
    assert_eq!(call_val(&tools, "do_replace", json!({"s": "abc", "old": "z", "new_s": "X"})), json!("abc"));
    assert_eq!(call_val(&tools, "do_replace", json!({"s": "a-b-a", "old": "a", "new_s": "ZZ"})), json!("ZZ-b-ZZ"));
    assert_eq!(call_val(&tools, "do_replace", json!({"s": "abc", "old": "", "new_s": "X"})), json!("abc"));
    assert_eq!(call_val(&tools, "do_replace", json!({"s": "aba", "old": "a", "new_s": ""})), json!("b"));

    // find（按字节偏移：中文每字 3 字节）
    assert_eq!(call_val(&tools, "do_find", json!({"s": "你好world", "part": "world"})), json!(6));
    assert_eq!(call_val(&tools, "do_find", json!({"s": "abc", "part": "z"})), json!(null));
    assert_eq!(call_val(&tools, "do_find", json!({"s": "abc", "part": ""})), json!(0));

    // lines
    assert_eq!(call_val(&tools, "do_lines", json!({"s": ""})), json!([]));
    assert_eq!(call_val(&tools, "do_lines", json!({"s": "a\r\nb\n"})), json!(["a", "b"]));
    assert_eq!(call_val(&tools, "do_lines", json!({"s": "a\n\nb"})), json!(["a", "", "b"]));

    // slice（按字符：中文和 emoji 各算一个）
    assert_eq!(call_val(&tools, "do_slice", json!({"s": "你😀好a", "start": 1, "end": 3})), json!("😀好"));
    assert_eq!(call_val(&tools, "do_slice", json!({"s": "abc", "start": 0, "end": 99})), json!("abc"));
    assert_eq!(call_val(&tools, "do_slice", json!({"s": "abc", "start": 3, "end": 1})), json!(""));

    // from_chars / code / from_code
    assert_eq!(call_val(&tools, "do_from_chars", json!({"cs": ["中", "😀", "A"]})), json!("中😀A"));
    assert_eq!(call_val(&tools, "do_code", json!({"c": "A"})), json!(65));
    assert_eq!(call_val(&tools, "do_from_code", json!({"n": 0x10FFFF})), json!("\u{10FFFF}"));
    assert_eq!(call_val(&tools, "do_from_code", json!({"n": 0xD800})), json!(null));
    assert_eq!(call_val(&tools, "do_from_code", json!({"n": 0x110000})), json!(null));

    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0);
}

// --- C5: std.collections 与 std.math 的 X 部分（含溢出/lo>hi 断线） ---

#[test]
fn t3_c5_std_collections_and_math_x_e2e() {
    let dir = temp_dir("c5_coll_math");
    let src = dir.join("c5.x");
    fs::write(
        &src,
        r#"use std.collections
use std.math

/// collections 与 math(X) 测试线。
strand CollMath @1 {
    /// pair。
    tool do_pair(a: I64, b: String) -> collections.Pair[I64, String] {
        return collections.pair(left: a, right: b)
    }
    /// range。
    tool do_range(s: I64, e: I64) -> List[I64] {
        return collections.range(start: s, end: e)
    }
    /// sum。
    tool do_sum(xs: List[I64]) -> I64 {
        return collections.sum(xs)
    }
    /// zip。
    tool do_zip(a: List[I64], b: List[String]) -> List[collections.Pair[I64, String]] {
        return collections.zip(left: a, right: b)
    }
    /// concat。
    tool do_concat(a: List[I64], b: List[I64]) -> List[I64] {
        return collections.concat(a: a, b: b)
    }
    /// math.min/max/clamp。
    tool do_min_i(a: I64, b: I64) -> I64 {
        return math.min(a: a, b: b)
    }
    /// math.max 字符串。
    tool do_max_s(a: String, b: String) -> String {
        return math.max(a: a, b: b)
    }
    /// math.clamp。
    tool do_clamp(x: I64, lo: I64, hi: I64) -> I64 {
        return math.clamp(x: x, lo: lo, hi: hi)
    }
}
"#,
    )
    .unwrap();
    let out = dir.join("out");
    build_x(&src, &out, &[]);
    let xs = out.join("c5.CollMath.xs");

    let rt = Runtime::new().unwrap();
    let id = rt.weave(&xs).unwrap();
    let tools = Tools::bind(&rt, id).unwrap();

    assert_eq!(call_val(&tools, "do_pair", json!({"a": 1, "b": "hi"})), json!({"left": 1, "right": "hi"}));
    assert_eq!(call_val(&tools, "do_range", json!({"s": 3, "e": 3})), json!([]));
    assert_eq!(call_val(&tools, "do_range", json!({"s": -2, "e": 2})), json!([-2, -1, 0, 1]));
    assert_eq!(call_val(&tools, "do_sum", json!({"xs": []})), json!(0));
    assert_eq!(call_val(&tools, "do_sum", json!({"xs": [10, 20, -5]})), json!(25));
    assert_eq!(
        call_val(&tools, "do_zip", json!({"a": [1, 2, 3], "b": ["x", "y"]})),
        json!([{"left": 1, "right": "x"}, {"left": 2, "right": "y"}])
    );
    assert_eq!(call_val(&tools, "do_concat", json!({"a": [], "b": [1, 2]})), json!([1, 2]));
    assert_eq!(call_val(&tools, "do_concat", json!({"a": [1], "b": [2, 3]})), json!([1, 2, 3]));

    assert_eq!(call_val(&tools, "do_min_i", json!({"a": 5, "b": 3})), json!(3));
    assert_eq!(call_val(&tools, "do_max_s", json!({"a": "apple", "b": "banana"})), json!("banana"));
    assert_eq!(call_val(&tools, "do_clamp", json!({"x": 5, "lo": 0, "hi": 10})), json!(5));
    assert_eq!(call_val(&tools, "do_clamp", json!({"x": -5, "lo": 0, "hi": 10})), json!(0));
    assert_eq!(call_val(&tools, "do_clamp", json!({"x": 15, "lo": 0, "hi": 10})), json!(10));

    // clamp lo > hi 断线
    assert!(tools.call("do_clamp", r#"{"x":5,"lo":10,"hi":0}"#, None).is_err());
    assert_eq!(rt.state(id), Some(State::Failed));

    // sum 溢出断线
    let id2 = rt.weave(&xs).unwrap();
    let tools2 = Tools::bind(&rt, id2).unwrap();
    let overflow_payload = format!(r#"{{"xs":[{},1]}}"#, i64::MAX);
    assert!(tools2.call("do_sum", &overflow_payload, None).is_err());
    assert_eq!(rt.state(id2), Some(State::Failed));

    rt.unweave_all();
    assert_eq!(rt.live_region_bytes(), 0);
}

// --- C6 & TN1–TN5: 14 个原生函数（v5 与 v6）、math/parse_float/time、签名拒检、内存归零与 Calculator 示例 ---

#[test]
fn t3_c6_tn1_to_tn5_native_v5_v6_and_calculator() {
    let dir = temp_dir("c6_native");
    let src = dir.join("nat.x");
    fs::write(
        &src,
        r#"use std.math
use std.text
use std.time

/// 覆盖全部 14 个原生函数。
strand NatAll @1 {
    /// 单参数学函数。
    tool m1(op: String, x: F64) -> F64 {
        if op == "sqrt" {
            return math.sqrt(x)
        }
        if op == "exp" {
            return math.exp(x)
        }
        if op == "ln" {
            return math.ln(x)
        }
        if op == "log10" {
            return math.log10(x)
        }
        if op == "sin" {
            return math.sin(x)
        }
        if op == "cos" {
            return math.cos(x)
        }
        if op == "tan" {
            return math.tan(x)
        }
        return math.abs(x)
    }
    /// 双参数学函数（检验不对称参数顺序）。
    tool m2(op: String, a: F64, b: F64) -> F64 {
        if op == "pow" {
            return math.pow(base: a, power: b)
        }
        return math.atan2(y: a, x: b)
    }
    /// 解析工具参数字符串。
    tool p_float(s: String) -> Result[F64, text.NumErr] {
        return text.parse_float(s)
    }
    /// 解析字面量与运行时拼接字符串。
    tool p_float_paths(prefix: String, suffix: String) -> Result[F64, text.NumErr] {
        const lit = text.parse_float("2.5e-3")?
        const joined = "\{prefix}\{suffix}"
        const dyn_v = text.parse_float(joined)?
        return ok(lit + dyn_v)
    }
    /// 时钟：now、unix_ms、since、monotonic。
    tool now_ms() -> I64 {
        const t = time.now()
        const _d = time.since(t)
        return time.unix_ms(t)
    }
    /// 单调时钟纳秒数。
    tool mono_ns() -> I64 {
        return time.to_ns(time.monotonic())
    }
}
"#,
    )
    .unwrap();
    // 把 `_d` 改成合法变量名 `elapsed`
    let fixed_src = fs::read_to_string(&src).unwrap().replace("const _d = time.since(t)", "const elapsed = time.since(t)\n        log(\"\\{elapsed}\")");
    fs::write(&src, fixed_src).unwrap();

    let out_v6 = dir.join("v6");
    let out_v5 = dir.join("v5");
    build_x(&src, &out_v6, &[]);
    build_x(&src, &out_v5, &["--xir", "0.1"]);

    let xs_v6 = out_v6.join("nat.NatAll.xs");
    let xs_v5 = out_v5.join("nat.NatAll.xs");

    let rt = Runtime::new().unwrap();
    let mut prev_mono = i64::MIN;

    for (tag, xs) in [("v6", &xs_v6), ("v5", &xs_v5)] {
        let id = rt.weave(xs).unwrap_or_else(|e| panic!("{tag} weave 失败: {e}"));
        let tools = Tools::bind(&rt, id).unwrap();

        // TN2: 8 个单参 + pow + atan2（含不对称顺序、非有限值、abs(-0.0)）
        let fval = |op: &str, x: f64| -> Value {
            call_val(&tools, "m1", json!({"op": op, "x": x}))
        };
        assert!((fval("sqrt", 9.0).as_f64().unwrap() - 3.0).abs() < 1e-12, "{tag}");
        assert_eq!(fval("sqrt", -1.0), json!("NaN"));
        assert_eq!(fval("exp", 1000.0), json!("Infinity"));
        assert!((fval("ln", 1.0).as_f64().unwrap() - 0.0).abs() < 1e-12);
        assert_eq!(fval("ln", 0.0), json!("-Infinity"));
        assert!((fval("log10", 1000.0).as_f64().unwrap() - 3.0).abs() < 1e-12);
        assert!((fval("sin", 0.0).as_f64().unwrap()).abs() < 1e-12);
        assert!((fval("cos", 0.0).as_f64().unwrap() - 1.0).abs() < 1e-12);
        assert!((fval("tan", 0.0).as_f64().unwrap()).abs() < 1e-12);
        let abs_neg_zero = fval("abs", -0.0).as_f64().unwrap();
        assert!(abs_neg_zero == 0.0 && abs_neg_zero.is_sign_positive(), "{tag} abs(-0.0) 应为 +0.0");

        let p23 = call_val(&tools, "m2", json!({"op": "pow", "a": 2.0, "b": 3.0})).as_f64().unwrap();
        let p32 = call_val(&tools, "m2", json!({"op": "pow", "a": 3.0, "b": 2.0})).as_f64().unwrap();
        assert!((p23 - 8.0).abs() < 1e-12 && (p32 - 9.0).abs() < 1e-12, "{tag} pow 参数顺序错误");

        let a_q1 = call_val(&tools, "m2", json!({"op": "atan2", "a": 1.0, "b": 0.0})).as_f64().unwrap();
        let a_q3 = call_val(&tools, "m2", json!({"op": "atan2", "a": -1.0, "b": -1.0})).as_f64().unwrap();
        assert!((a_q1 - std::f64::consts::FRAC_PI_2).abs() < 1e-12);
        assert!((a_q3 + 3.0 * std::f64::consts::FRAC_PI_4).abs() < 1e-12);

        // TN3: parse_float 三条路径（字面量、参数、运行时拼接）与正反用例
        assert_eq!(call_val(&tools, "p_float", json!({"s": "1"})), json!({"ok": 1.0}));
        assert_eq!(call_val(&tools, "p_float", json!({"s": "-1.5"})), json!({"ok": -1.5}));
        assert_eq!(call_val(&tools, "p_float", json!({"s": "1E10"})), json!({"ok": 1e10}));
        assert_eq!(call_val(&tools, "p_float", json!({"s": "1e400"})), json!({"ok": "Infinity"}));
        assert_eq!(call_val(&tools, "p_float", json!({"s": "1e-400"})), json!({"ok": 0.0}));
        assert_eq!(call_val(&tools, "p_float", json!({"s": "inf"})), json!({"ok": "Infinity"}));
        assert_eq!(call_val(&tools, "p_float", json!({"s": "+inf"})), json!({"ok": "Infinity"}));
        assert_eq!(call_val(&tools, "p_float", json!({"s": "-inf"})), json!({"ok": "-Infinity"}));
        assert_eq!(call_val(&tools, "p_float", json!({"s": "nan"})), json!({"ok": "NaN"}));
        assert_eq!(call_val(&tools, "p_float", json!({"s": ""})), json!({"err": "empty"}));
        for bad in [".5", "5.", "1e", "Infinity", "NaN", " 1.0", "1_0.0", "1\0", "１.0"] {
            assert_eq!(
                call_val(&tools, "p_float", json!({"s": bad})),
                json!({"err": "invalid"}),
                "{tag} parse_float({bad:?}) 应报 invalid"
            );
        }
        let dyn_sum = call_val(&tools, "p_float_paths", json!({"prefix": "1.", "suffix": "5"}))["ok"]
            .as_f64()
            .unwrap();
        assert!((dyn_sum - 1.5025).abs() < 1e-12);

        // TN4: time.now / unix_ms 与系统时间接近，monotonic 不回退
        let host_ms = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_millis() as i64;
        let got_ms = call_val(&tools, "now_ms", json!({})).as_i64().unwrap();
        assert!((got_ms - host_ms).abs() < 60_000, "{tag} now_ms 偏差过大: got={got_ms}, host={host_ms}");

        let m1 = call_val(&tools, "mono_ns", json!({})).as_i64().unwrap();
        let m2 = call_val(&tools, "mono_ns", json!({})).as_i64().unwrap();
        assert!(m1 >= prev_mono && m2 >= m1, "{tag} monotonic 不应回退: {prev_mono} -> {m1} -> {m2}");
        prev_mono = m2;

        // TN5: 反复调用 + 卸载后内存归零
        rt.unweave(id);
        assert_eq!(rt.live_region_bytes(), 0, "{tag} 拆出后内存区应归零");
    }

    // TN1: 错误原生函数签名在镜像生成前拒绝
    let bad_xir = dir.join("bad_native.xir");
    fs::write(
        &bad_xir,
        r#"xir 0.2
unit "bad.Nat"
extern func @native.math_sqrt(ptr, i64) -> (f64)
strand "bad.Nat" @1 {
    state size 0 align 1
    weave @bad.Nat.weave frame 4 align 4
}
func @bad.Nat.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i64 4
    v2 = call @native.math_sqrt(v0, v1)
    v3 = iconst.i32 0
    return v3
}
"#,
    )
    .unwrap();
    let unit = x_codegen::read_unit(&fs::read_to_string(&bad_xir).unwrap()).unwrap();
    let bad_xs = dir.join("bad.xs");
    assert!(
        x_codegen::build(&unit, &bad_xs).is_err(),
        "错误参数类型的 @native.math_sqrt 应在镜像生成前拒绝"
    );
    assert!(!bad_xs.exists(), "被拒绝后不应生成镜像");

    // Calculator 示例端到端验证
    let calc_src = workspace_root().join("runtime").join("host").join("demo").join("calculator.x");
    if calc_src.exists() {
        let calc_out = dir.join("calc");
        build_x(&calc_src, &calc_out, &[]);
        let calc_xs = calc_out.join("calculator.Calculator.xs");
        let cid = rt.weave(&calc_xs).unwrap();
        assert_eq!(rt.state(cid), Some(State::Active));
        rt.unweave(cid);
        assert_eq!(rt.live_region_bytes(), 0);
    }
}
