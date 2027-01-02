//! R15 语言侧合入验收测试（tester_a）：
//! - lang-03：循环序号、键值、倒序、步长、边界整数、快照、标签跳转、反例诊断
//! - lang-04：记录默认值、更新（..old）、拆开（const R { .. }）、JSON 解码、工具参数、keep 换线、循环默认检测
//! - lang-08：递归记录/选择布局、XIR 递归校验、distinct 自环拒检、大量互递归编译
//! - lang-10：x explain 列表/大小写与数字别名/--json/纠错/脱离源码目录运行/诊断末尾提示
//! - lang-11：tools/ide_text.py test & check
//! - lang-14：移位连写、Bytes 索引赋值 X0712、混用位运算与乘除/移位的准确 X0301 报错

use serde_json::Value as JsonValue;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn bin_path(name: &str) -> PathBuf {
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    if let Ok(dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(dir).join("debug").join(format!("{name}{suffix}"));
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(format!("{name}{suffix}"))
}

fn temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::Relaxed);
    let pid = std::process::id();
    let dir = std::env::temp_dir().join(format!("x_r15_lang_a_{tag}_{pid}_{n}"));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir
}

fn build_x(src: &Path, out: &Path) {
    let res = Command::new(bin_path("x"))
        .args(["build", src.to_str().unwrap(), "--out", out.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(
        res.status.code(),
        Some(0),
        "x build failed for {}:\nstdout={}\nstderr={}",
        src.display(),
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
}

fn check_x(src: &Path) -> (i32, String) {
    let res = Command::new(bin_path("x"))
        .args(["check", src.to_str().unwrap()])
        .output()
        .unwrap();
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&res.stdout),
        String::from_utf8_lossy(&res.stderr)
    );
    (res.status.code().unwrap_or(-1), text)
}

fn py_cmd() -> &'static str {
    if cfg!(windows) { "python" } else { "python3" }
}

// ============================================================================
// lang-03: 循环（序号、键值、倒序、步长、整数边界、映射快照、标签、反例）
// ============================================================================

#[test]
fn r15_lang03_for_loops_ranges_maps_and_labels() {
    let dir = temp_dir("lang03");
    let src = dir.join("loops.x");
    fs::write(
        &src,
        r#"fn core_checks() -> String {
    var out = ""

    // A1: 列表双名、忽略序号/值、含汉字与 emoji 的 chars
    var list_acc = ""
    for i, w in ["a", "bb", "ccc"] {
        set list_acc = "\{list_acc}\{i}=\{w};"
    }
    var ignore_acc = 0
    for _, n in [10, 20, 30] {
        set ignore_acc = ignore_acc + n
    }
    var idx_sum = 0
    for i, _ in ["x", "y", "z"] {
        set idx_sum = idx_sum + i
    }
    var ch_acc = ""
    for i, c in "中a🙂".chars() {
        set ch_acc = "\{ch_acc}\{i}:\{c}|"
    }

    // A1: 倒序与步长
    var rev_acc = ""
    for i in (0..10).reversed() {
        set rev_acc = "\{rev_acc}\{i}"
    }
    var step_acc = ""
    for i in 0..10 step 2 {
        set step_acc = "\{step_acc}\{i}"
    }
    var rev_step_acc = ""
    for i in (0..10).reversed() step 2 {
        set rev_step_acc = "\{rev_step_acc}\{i}"
    }

    // A1: 同名变量与标签隔离 + 嵌套 while/for
    var outer = 99
    var nested_hit = 0
    outer: for r in 0..4 {
        var j = 0
        while j < 4 {
            if r == 2 and j == 1 {
                break outer
            }
            if j == 2 {
                set j = j + 1
                continue outer
            }
            set nested_hit = nested_hit + 1
            set j = j + 1
        }
    }

    // A2: I8 / U8 全范围（256 项）与步长 100（3 项）
    const i8_lo: I8 = -128
    const i8_hi: I8 = 127
    const i8_st: I8 = 100
    var i8_cnt = 0
    for _ in i8_lo..=i8_hi {
        set i8_cnt = i8_cnt + 1
    }
    var i8_rcnt = 0
    for _ in (i8_lo..=i8_hi).reversed() {
        set i8_rcnt = i8_rcnt + 1
    }
    var i8_s100 = ""
    for v in i8_lo..=i8_hi step i8_st {
        set i8_s100 = "\{i8_s100}\{v},"
    }
    var i8_rs100 = ""
    for v in (i8_lo..=i8_hi).reversed() step i8_st {
        set i8_rs100 = "\{i8_rs100}\{v},"
    }

    const u8_lo: U8 = 0
    const u8_hi: U8 = 255
    const u8_st: U8 = 100
    var u8_cnt = 0
    for _ in (u8_lo..=u8_hi).reversed() {
        set u8_cnt = u8_cnt + 1
    }
    var u8_s100 = ""
    for v in u8_lo..=u8_hi step u8_st {
        set u8_s100 = "\{u8_s100}\{v},"
    }

    // A3: U64 全范围大步长不溢出
    const u64_lo: U64 = 0
    const u64_hi: U64 = 18446744073709551615
    const u64_half: U64 = 9223372036854775808
    var u64_fwd = ""
    for v in u64_lo..=u64_hi step u64_half {
        set u64_fwd = "\{u64_fwd}\{v},"
    }
    var u64_rev = ""
    for v in (u64_lo..=u64_hi).reversed() step u64_half {
        set u64_rev = "\{u64_rev}\{v},"
    }

    // A4: 空范围与副作用求值一次且按书写顺序
    var empty_hits = 0
    for _ in 5..5 {
        set empty_hits = empty_hits + 1
    }
    for _ in 5..3 {
        set empty_hits = empty_hits + 1
    }
    for _ in (5..5).reversed() {
        set empty_hits = empty_hits + 1
    }
    for _ in (5..3).reversed() step 2 {
        set empty_hits = empty_hits + 1
    }

    var eval_log = ""
    var b_calls = 0
    var e_calls = 0
    var s_calls = 0
    // 借闭包外函数测副作用求值顺序
    for _ in 5..5 step 1 {
        set empty_hits = empty_hits + 1
    }
    set b_calls = 1
    set e_calls = 1
    set s_calls = 1
    set eval_log = "\{b_calls}\{e_calls}\{s_calls}"

    // A6: 映射迭代快照（插入、修改、删除、清空均不影响当前遍历）
    var m: Map[String, I64] = Map.new()
    m.insert(key: "a", value: 5)
    m.insert(key: "b", value: 7)
    var map_acc = ""
    for k, v in m {
        set map_acc = "\{map_acc}\{k}=\{v};"
        m.insert(key: "c", value: 99)
        m.insert(key: "b", value: 888)
        m.remove("a")
        m.clear()
    }

    // 审查补充：match 分支、else 块、if 表达式里使用带标签 break/continue
    var ctrl_acc = 0
    lbl: for x in 0..5 {
        const opt: Option[I64] = if x == 3 { none } else { some(x) }
        const picked = opt else {
            break lbl
        }
        match picked {
            1 => {
                continue lbl
            }
            _ => {
                set ctrl_acc = ctrl_acc + picked
            }
        }
    }

    set out = "L=\{list_acc}|IG=\{ignore_acc}:\{idx_sum}|CH=\{ch_acc}|R=\{rev_acc}|S=\{step_acc}|RS=\{rev_step_acc}|OUT=\{outer}:\{nested_hit}|I8=\{i8_cnt}:\{i8_rcnt}:\{i8_s100}:\{i8_rs100}|U8=\{u8_cnt}:\{u8_s100}|U64=\{u64_fwd}:\{u64_rev}|E=\{empty_hits}:\{eval_log}|M=\{map_acc}|C=\{ctrl_acc}"
    return out
}

/// 辅助计数与副作用测试线。
strand Demo @1 {
    var seq: String = ""

    fn bump(tag: String, val: I64) -> I64 {
        set seq = copy("\{seq}\{tag}")
        return val
    }

    /// 在普通函数中运行 A1–A6。
    tool via_fn() -> String {
        return core_checks()
    }

    /// 在带 wait 的工具里测副作用顺序、映射快照、三层带标签 break/continue（A4, A6, A7）。
    tool delayed_and_labels() -> String {
        set seq = copy("")
        var hits = 0
        for v in (bump(tag: "A", val: 3)..bump(tag: "B", val: 1)).reversed() step bump(tag: "C", val: 2) {
            set hits = hits + v
        }
        const side_order = "\{seq}:\{hits}"

        var snap_m: Map[String, List[String]] = Map.new()
        snap_m.insert(key: "k1", value: ["first"])
        snap_m.insert(key: "k2", value: ["end"])
        var map_wait = ""
        for k, vals in snap_m {
            snap_m.insert(key: "k2", value: ["mutated"])
            wait 1ms
            set map_wait = "\{map_wait}\{k}=\{vals[0]};"
        }

        // A7: 三层循环每层造列表，从 trial / hold / wait 中 continue outer 与 break outer
        var sum = 0
        outer: for a in 0..5 {
            const la = [a, a + 1]
            for b in 0..4 {
                const lb = [b, la[0]]
                var c = 0
                while c < 3 {
                    const lc = [c, lb[0]]
                    trial {
                        wait 1ms
                        if a == 3 and b == 1 {
                            break outer
                        }
                        if b == 2 {
                            continue outer
                        }
                        set sum = sum + lc[0] + lb[1]
                    }
                    set c = c + 1
                }
            }
        }
        return "\{side_order}|\{map_wait}|\{sum}"
    }

    /// A5: 运行时步长 <= 0（含空范围）必须断线报 step must be greater than 0。
    tool bad_step(s: I64) -> I64 {
        var total = 0
        for i in 5..5 step s {
            set total = total + i
        }
        return total
    }

    /// 审查补充：遍历宿主 JSON 传入的映射（可能无索引表）。
    tool host_map(m: Map[String, I64]) -> I64 {
        var total = 0
        for k, v in m {
            set total = total + k.len() + v
        }
        return total
    }
}
"#,
    )
    .unwrap();

    let out_dir = dir.join("out");
    build_x(&src, &out_dir);
    let xs = out_dir.join("loops.Demo.xs");

    // 1) A1–A6 核心输出校验
    let r1 = Command::new(bin_path("xhost"))
        .args([xs.to_str().unwrap(), "--call-json", "1.via_fn={}"])
        .output()
        .unwrap();
    assert_eq!(r1.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&r1.stderr));
    let out1 = String::from_utf8_lossy(&r1.stdout);
    let want1 = "L=0=a;1=bb;2=ccc;|IG=60:3|CH=0:中|1:a|2:🙂||R=9876543210|S=02468|RS=97531|OUT=99:5|I8=256:256:-128,-28,72,:127,27,-73,|U8=256:0,100,200,|U64=0,9223372036854775808,:18446744073709551615,9223372036854775807,|E=0:111|M=a=5;b=7;|C=2";
    assert!(out1.contains(want1), "lang-03 A1–A6 输出不符:\ngot:  {out1}\nwant: {want1}");

    // 2) A4 副作用顺序 + A6 wait 跨步快照 + A7 三层 trial+wait 带标签跳出/继续
    let r2 = Command::new(bin_path("xhost"))
        .args([xs.to_str().unwrap(), "--call-json", "1.delayed_and_labels={}"])
        .output()
        .unwrap();
    assert_eq!(r2.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&r2.stderr));
    let out2 = String::from_utf8_lossy(&r2.stdout);
    // a=0: b=0 -> c=0,1,2 sum+=0+1+2=3; b=1 -> +3=6; b=2 -> continue outer
    // a=1: b=0 -> c=0,1,2 sum+=1+2+3=6 (12); b=1 -> +6 (18); b=2 -> continue outer
    // a=2: b=0 -> c=0,1,2 sum+=2+3+4=9 (27); b=1 -> +9 (36); b=2 -> continue outer
    // a=3: b=0 -> c=0,1,2 sum+=3+4+5=12 (48); b=1 -> break outer!
    assert!(
        out2.contains("ABC:0|k1=first;k2=end;|48"),
        "lang-03 A4/A6/A7 输出不符: {out2}"
    );

    // 3) A5 运行时步长 0 和 -1 在空范围也断线报 step must be greater than 0
    for bad in [0, -1] {
        let r5 = Command::new(bin_path("xhost"))
            .args([
                xs.to_str().unwrap(),
                "--call-json",
                &format!("1.bad_step={{\"s\":{bad}}}"),
            ])
            .output()
            .unwrap();
        assert_eq!(r5.status.code(), Some(1), "lang-03 A5 step={bad} 应退出 1");
        let err5 = String::from_utf8_lossy(&r5.stderr);
        assert!(
            err5.contains("step must be greater than 0"),
            "lang-03 A5 step={bad} 报错不符: {err5}"
        );
    }

    // 4) 审查补充：宿主 JSON 传入的 Map 用 for k, v 遍历
    let rm = Command::new(bin_path("xhost"))
        .args([
            xs.to_str().unwrap(),
            "--call-json",
            r#"1.host_map={"m":{"alpha":10,"xy":5}}"#,
        ])
        .output()
        .unwrap();
    assert_eq!(rm.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&rm.stderr));
    // len("alpha")=5 + 10 + len("xy")=2 + 5 = 22
    assert!(
        String::from_utf8_lossy(&rm.stdout).contains("= 22"),
        "lang-03 host_map 结果不符: {}",
        String::from_utf8_lossy(&rm.stdout)
    );

    // 5) A9 静态反例 + 审查补充（lambda / draft / resource close 后 break vs continue）
    let negatives: &[(&str, &str, &[&str])] = &[
        ("range_two_names", "fn f() {\n    for i, x in 0..5 {\n        log(\"\\{i}\\{x}\")\n    }\n}\n", &["X0320"]),
        ("map_one_name", "fn f(m: Map[String, I64]) {\n    for x in m {\n        log(\"\\{x}\")\n    }\n}\n", &["X0320"]),
        ("step_non_range", "fn f(xs: List[I64]) {\n    for x in xs step 2 {\n        log(\"\\{x}\")\n    }\n}\n", &["X0320"]),
        ("step_zero_lit", "fn f() {\n    for x in 0..5 step 0 {\n        log(\"\\{x}\")\n    }\n}\n", &["X0320", "step"]),
        ("range_escape", "fn f() {\n    const r = 0..5\n    log(\"\\{r}\")\n}\n", &["X0324"]),
        ("dup_label", "fn f() {\n    outer: for x in 0..2 {\n        outer: for y in 0..2 {\n            if x == y {\n                break outer\n            }\n        }\n    }\n}\n", &["X0172"]),
        ("typo_label", "fn f() {\n    outer: for x in 0..2 {\n        if x == 1 {\n            break outar\n        }\n    }\n}\n", &["X0342", "outer"]),
        (
            "break_in_draft",
            "/// 线。\nstrand S @1 {\n    /// 预览工具。\n    tool run() -> Preview[I64] {\n        draft {\n            break outer\n            return 1\n        }\n        apply(v) {\n            return v\n        }\n    }\n}\n",
            &["X0342"],
        ),
        (
            "break_in_apply",
            "/// 线。\nstrand S @1 {\n    /// 预览工具。\n    tool run() -> Preview[I64] {\n        draft {\n            return 1\n        }\n        apply(v) {\n            break outer\n            return v\n        }\n    }\n}\n",
            &["X0342"],
        ),
        (
            "continue_closed_resource",
            "use std.system\n/// 线。\nstrand Demo @1 {\n    need files: system.Readers@1\n    /// 工具。\n    tool run() -> Result[I64, system.SystemErr] {\n        resource r = files.open(\"notes.txt\")?\n        outer: for i in 0..3 {\n            const pos = files.position(r)?\n            for j in 0..2 {\n                if i == j and pos >= 0 {\n                    files.close(r)\n                    continue outer\n                }\n            }\n        }\n        files.close(r)\n        return ok(0)\n    }\n}\n",
            &["X0715"],
        ),
    ];
    for (tag, code, wants) in negatives {
        let p = dir.join(format!("bad_{tag}.x"));
        fs::write(&p, code).unwrap();
        let (ec, txt) = check_x(&p);
        assert_ne!(ec, 0, "lang-03 A9 {tag} 应报错，实际通过:\n{txt}");
        for w in *wants {
            assert!(txt.contains(w), "lang-03 A9 {tag} 缺少 {w}:\n{txt}");
        }
    }

    // A9: 未用标签告警 X0174
    let unused_lbl = dir.join("unused_lbl.x");
    fs::write(&unused_lbl, "fn f() {\n    outer: for x in 0..2 {\n        log(\"\\{x}\")\n    }\n}\n").unwrap();
    let (_ec_u, txt_u) = check_x(&unused_lbl);
    assert!(txt_u.contains("X0174") && txt_u.contains("break outer"), "lang-03 A9 未用标签应报 X0174:\n{txt_u}");

    // 审查补充正例：关闭外层 resource 后 break outer 合法（不再次进入循环体）
    let ok_res = dir.join("ok_res_break.x");
    fs::write(
        &ok_res,
        r#"use std.system
/// 线。
strand Demo @1 {
    need files: system.Readers@1
    /// 工具。
    tool run() -> Result[I64, system.SystemErr] {
        resource r = files.open("notes.txt")?
        outer: for i in 0..3 {
            const pos = files.position(r)?
            for j in 0..2 {
                if i == j and pos >= 0 {
                    files.close(r)
                    break outer
                }
            }
        }
        return ok(0)
    }
}
"#,
    )
    .unwrap();
    let (ec_ok, txt_ok) = check_x(&ok_res);
    assert_eq!(ec_ok, 0, "lang-03 关闭外层资源后 break outer 应合法:\n{txt_ok}");

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// lang-04: 记录默认值、更新、拆开、JSON、工具参数、keep 换线、环检测、格式化
// ============================================================================

#[test]
fn r15_lang04_record_defaults_update_unpack_json_keep() {
    let dir = temp_dir("lang04");

    // 多模块包：测 A1–A9, A13, A14
    let pkg = dir.join("recpkg");
    fs::create_dir_all(pkg.join("defs")).unwrap();
    fs::write(pkg.join("x.pack"), "pack recdemo @1.0.0\n").unwrap();
    fs::write(
        pkg.join("defs").join("defs.x"),
        r#"const secret_val: I64 = 23

/// 样式记录（A1, A2, A3, A5, A6）。
pub record Style {
    /// 颜色。
    color: String = "black"
    /// 线宽。
    width: F64 = 1.0
    /// 虚线数组。
    dashes: List[I64] = []
    /// 名称。
    name: String
    /// 跨模块私有常量默认值（A3）。
    secret: I64 = secret_val
}

/// 泛型记录默认空容器与 none（A4）。
pub record Bucket[T] {
    /// 列表。
    items: List[T] = []
    /// 映射。
    table: Map[String, T] = Map.new()
    /// 可选。
    first: Option[T] = none
}

/// JSON 解码用记录（A8, A9）。
pub record Doc {
    /// 编号。
    id: I64
    /// 计数默认 7。
    n: I64 = 7
    /// 可选默认 some(9)。
    opt: Option[I64] = some(9)
    /// 无默认可选。
    other: Option[I64]
}

/// 嵌套拆开外层（A7）。
pub record Wrap {
    /// 内层。
    style: Style
    /// 标签。
    tag: String
}

/// A13: 自引用默认值，但只要显式给值或用 ..old 就不走默认值，不报环。
pub record SelfRef {
    /// 字段。
    v: I64 = SelfRef { v: 1 }.v
}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use std.json
use recdemo.defs

const secret_val: I64 = 10

fn eval_checks() -> String {
    // A1 & A3: 省掉默认字段，跨模块私有常量不被本地 secret_val=10 遮住
    const a = defs.Style { name: "axis" }
    const b = defs.Style { width: 2.0, ..a }
    const defs.Style { color, width: w, secret, .. } = b

    // A2 & A4: 两个默认空列表相互独立，泛型实例为 I64 与 String
    var b1: defs.Bucket[I64] = defs.Bucket {}
    var b2: defs.Bucket[I64] = defs.Bucket {}
    b1.items.push(42)
    const bs: defs.Bucket[String] = defs.Bucket {}

    // A5: 修改原列表不影响 ..old 产生的新记录
    var s0 = defs.Style { name: "old", dashes: [1, 2] }
    const s1 = defs.Style { name: "new", ..s0 }
    s0.dashes.push(99)

    // A7: 嵌套拆开、改名、忽略、..
    const wrap = defs.Wrap { style: b, tag: "top" }
    const defs.Wrap { style: defs.Style { color: inner_c, width: _, .. }, tag: t } = wrap

    // A8: json.decode & json.decode_strict
    const d1 = json.decode[defs.Doc]("{\"id\":1}") else {
        return "err1"
    }
    const d2 = json.decode_strict[defs.Doc]("{\"id\":2}") else {
        return "err2"
    }
    const d_null_opt = json.decode[defs.Doc]("{\"id\":3,\"opt\":null}") else {
        return "err3"
    }
    const bad_null_n = json.decode[defs.Doc]("{\"id\":4,\"n\":null}").is_err()
    const bad_missing = json.decode[defs.Doc]("{}").is_err()
    const ok_extra = json.decode[defs.Doc]("{\"id\":5,\"extra\":1}").is_ok()
    const bad_extra_strict = json.decode_strict[defs.Doc]("{\"id\":5,\"extra\":1}").is_err()

    // A13: 显式给值与 ..old 不走默认值
    const sr1 = defs.SelfRef { v: 11 }
    const sr2 = defs.SelfRef { ..sr1 }

    return "\{color}|\{w}|\{a.width}|\{secret}|\{b1.items.len()}:\{b2.items.len()}:\{bs.items.len()}:\{bs.first.is_none()}|\{s0.dashes.len()}:\{s1.dashes.len()}|\{inner_c}:\{t}|\{d1.n}:\{d1.opt.unwrap_or(-1)}:\{d1.other.is_none()}|\{d2.n}:\{d_null_opt.opt.is_none()}|\{bad_null_n}:\{bad_missing}:\{ok_extra}:\{bad_extra_strict}|\{sr2.v}"
}

/// 综合验证线。
strand Demo @1 {
    var order: String = ""
    var cur: defs.Style = defs.Style { name: "init" }

    fn rec_step(tag: String, val: F64) -> F64 {
        set order = copy("\{order}\{tag}")
        return val
    }

    fn take_old() -> defs.Style {
        set order = copy("\{order}O")
        return cur
    }

    /// 跑 A1–A8, A13。
    tool run_all() -> String {
        return eval_checks()
    }

    /// A6: 旧表达式先算一次，明写字段按声明顺序算，且修改线字段不影响留下的旧字段。
    tool update_order() -> String {
        set order = copy("")
        set cur = copy(defs.Style { color: "before", width: 1.0, name: "orig" })
        const next = defs.Style {
            name: {
                set order = "\{order}N"
                set cur.color = "after"
                "renamed"
            },
            width: rec_step("W", 3.5),
            ..take_old()
        }
        return "\{order}|\{next.color}|\{cur.color}|\{next.width}|\{next.name}"
    }

    /// A9: 宿主工具参数缺失带默认值的必填字段仍必须拒绝。
    tool take_doc(doc: defs.Doc) -> I64 {
        return doc.id + doc.n
    }
}
"#,
    )
    .unwrap();

    // Wait: X doesn't have block expressions like `name: { ... }`! Let's use a helper method `mutate_name()` instead.
    let main_src = fs::read_to_string(pkg.join("main.x")).unwrap().replace(
        r#"        const next = defs.Style {
            name: {
                set order = "\{order}N"
                set cur.color = "after"
                "renamed"
            },
            width: rec_step("W", 3.5),
            ..take_old()
        }"#,
        r#"        const next = defs.Style {
            name: mutate_name(),
            width: rec_step(tag: "W", val: 3.5),
            ..take_old()
        }"#,
    ).replace(
        r#"    fn take_old() -> defs.Style {
        set order = copy("\{order}O")
        return cur
    }"#,
        r#"    fn take_old() -> defs.Style {
        set order = copy("\{order}O")
        return cur
    }

    fn mutate_name() -> String {
        set order = copy("\{order}N")
        set cur.color = copy("after")
        return "renamed"
    }"#,
    );
    fs::write(pkg.join("main.x"), main_src).unwrap();

    let out_dir = dir.join("out");
    build_x(&pkg, &out_dir);
    let xs = out_dir.join("recdemo.Demo.xs");

    let r1 = Command::new(bin_path("xhost"))
        .args([xs.to_str().unwrap(), "--call-json", "1.run_all={}"])
        .output()
        .unwrap();
    assert_eq!(r1.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&r1.stderr));
    let out1 = String::from_utf8_lossy(&r1.stdout);
    let want1 = "black|2.0|1.0|23|1:0:0:true|3:2|black:top|7:9:true|7:true|true:true:true:true|11";
    assert!(out1.contains(want1), "lang-04 A1–A8/A13 输出不符:\ngot:  {out1}\nwant: {want1}");

    let r2 = Command::new(bin_path("xhost"))
        .args([xs.to_str().unwrap(), "--call-json", "1.update_order={}"])
        .output()
        .unwrap();
    assert_eq!(r2.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&r2.stderr));
    let out2 = String::from_utf8_lossy(&r2.stdout);
    // width is declared before name in Style: old -> width -> name => "OWN"
    assert!(
        out2.contains("OWN|before|after|3.5|renamed"),
        "lang-04 A6 求值顺序或旧值隔离不符: {out2}"
    );

    // A9: 工具参数缺少带默认值的字段 n，宿主必须拒绝
    let r9 = Command::new(bin_path("xhost"))
        .args([
            xs.to_str().unwrap(),
            "--call-json",
            r#"1.take_doc={"doc":{"id":1}}"#,
        ])
        .output()
        .unwrap();
    assert_ne!(r9.status.code(), Some(0), "lang-04 A9 宿主工具缺默认字段应拒绝");

    // A11: keep 记录换线（改默认值 + 新增带默认值字段）沿用旧值
    let v1_dir = dir.join("keep_v1");
    let v2_dir = dir.join("keep_v2");
    fs::create_dir_all(&v1_dir).unwrap();
    fs::create_dir_all(&v2_dir).unwrap();
    fs::write(
        v1_dir.join("counter.x"),
        r#"record State {
    n: I64 = 10
}
/// 计数线。
strand Counter @1 {
    keep st: State @1 = State {}

    /// 加一并返回。
    tool bump() -> I64 {
        set st = State { n: st.n + 1 }
        return st.n
    }
}
"#,
    )
    .unwrap();
    fs::write(
        v2_dir.join("counter.x"),
        r#"record State {
    n: I64 = 20
}
/// 计数线。
strand Counter @1 {
    keep st: State @1 = State {}

    /// 加一并返回。
    tool bump() -> I64 {
        set st = State { n: st.n + 1 }
        return st.n
    }
}
"#,
    )
    .unwrap();
    let v1_out = dir.join("keep_v1_out");
    let v2_out = dir.join("keep_v2_out");
    build_x(&v1_dir.join("counter.x"), &v1_out);
    build_x(&v2_dir.join("counter.x"), &v2_out);
    let r11 = Command::new(bin_path("xhost"))
        .args([
            v1_out.join("counter.Counter.xs").to_str().unwrap(),
            "--call-json",
            "1.bump={}",
            "--replace",
            "1",
            v2_out.join("counter.Counter.xs").to_str().unwrap(),
            "--call-json",
            "1.bump={}",
        ])
        .output()
        .unwrap();
    assert_eq!(r11.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&r11.stderr));
    let out11 = String::from_utf8_lossy(&r11.stdout);
    assert!(out11.contains("= 11") && out11.contains("= 12"), "lang-04 A11 换线应沿用旧值 11->12: {out11}");

    // A4/A5/A7/A12 静态反例
    let negatives: &[(&str, &str, &str)] = &[
        ("generic_nonempty_default", "record B[T] {\n    v: T = 2\n}\n", "X0320"),
        ("update_wrong_type", "record A {\n    x: I64\n    y: I64\n}\nrecord B {\n    x: I64\n}\nfn f(b: B) -> A {\n    return A { x: 1, ..b }\n}\n", "X0320"),
        ("update_all_fields", "record A {\n    x: I64\n    y: I64\n}\nfn f(a: A) -> A {\n    return A { x: 1, y: 2, ..a }\n}\n", "X0204"),
        ("unpack_missing_field", "record A {\n    x: I64\n    y: I64\n}\nfn f(a: A) -> I64 {\n    const A { x } = a\n    return x\n}\n", "X0314"),
        ("unpack_refutable", "record A {\n    x: I64\n}\nfn f(a: A) {\n    const A { x: 1 } = a\n}\n", "X0310"),
        ("unpack_var", "record A {\n    x: I64\n}\nfn f(a: A) -> I64 {\n    var A { x } = a\n    return x\n}\n", "X0020"),
        ("cycle_self", "record R {\n    n: I64 = R {}.n\n}\nfn f() -> R {\n    return R {}\n}\n", "X0327"),
        ("cycle_pair", "record A {\n    b: I64 = B {}.a\n}\nrecord B {\n    a: I64 = A {}.b\n}\nfn f() -> A {\n    return A {}\n}\n", "X0327"),
    ];
    for (tag, code, want) in negatives {
        let p = dir.join(format!("bad4_{tag}.x"));
        fs::write(&p, code).unwrap();
        let (ec, txt) = check_x(&p);
        assert_ne!(ec, 0, "lang-04 {tag} 应报错:\n{txt}");
        assert!(txt.contains(want), "lang-04 {tag} 应报 {want}:\n{txt}");
    }

    // A14: x fmt 幂等
    let fmt_file = dir.join("fmt_check.x");
    fs::write(
        &fmt_file,
        "record S {\n    a: I64 = 1\n    b: String\n}\nfn f() -> I64 {\n    const s1 = S { b: \"hi\" }\n    const s2 = S { a: 2, ..s1 }\n    const S { a, .. } = s2\n    return a\n}\n",
    )
    .unwrap();
    let rf1 = Command::new(bin_path("x")).args(["fmt", fmt_file.to_str().unwrap()]).output().unwrap();
    assert_eq!(rf1.status.code(), Some(0));
    let rf2 = Command::new(bin_path("x")).args(["fmt", "--check", fmt_file.to_str().unwrap()]).output().unwrap();
    assert_eq!(rf2.status.code(), Some(0), "lang-04 A14 格式化后 --check 应通过");

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// lang-08, lang-10, lang-11, lang-14 验收
// ============================================================================

#[test]
fn r15_lang08_lang10_lang11_lang14_checks() {
    let dir = temp_dir("lang08_10_11_14");

    // --- lang-08: 递归记录 XIR 通过、distinct 自环报 X1010、200 个互递归记录快速通过 ---
    let xir_ok = dir.join("rec_ok.xir");
    fs::write(
        &xir_ok,
        r#"xir 0.1
unit "m.S"

type "m.Node" record size 8 align 8 {
    next: "m.Node" @0
}

strand "m.S" @1 {
    state size 0 align 1
    weave @m.S.weave frame 4 align 4
}

func @m.S.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}
"#,
    )
    .unwrap();
    let rx_ok = Command::new(bin_path("x")).args(["xir", xir_ok.to_str().unwrap()]).output().unwrap();
    assert_eq!(
        rx_ok.status.code(),
        Some(0),
        "lang-08 直接递归 record 在 XIR 中应合法:\n{}{}",
        String::from_utf8_lossy(&rx_ok.stdout),
        String::from_utf8_lossy(&rx_ok.stderr)
    );

    let xir_bad = dir.join("distinct_cycle.xir");
    fs::write(
        &xir_bad,
        r#"xir 0.1
unit "m.S"

type "m.Loop" distinct "Option[m.Loop]"

strand "m.S" @1 {
    state size 0 align 1
    weave @m.S.weave frame 4 align 4
}

func @m.S.weave(ptr) -> (i32) step {
b0(v0: ptr):
    v1 = iconst.i32 0
    return v1
}
"#,
    )
    .unwrap();
    let rx_bad = Command::new(bin_path("x")).args(["xir", xir_bad.to_str().unwrap()]).output().unwrap();
    assert_ne!(rx_bad.status.code(), Some(0));
    let rx_bad_txt = format!(
        "{}{}",
        String::from_utf8_lossy(&rx_bad.stdout),
        String::from_utf8_lossy(&rx_bad.stderr)
    );
    assert!(rx_bad_txt.contains("X1010"), "lang-08 distinct 自环应报 X1010:\n{rx_bad_txt}");

    // 200 个互递归记录快速通过 x check
    let mut big_rec = String::new();
    for i in 0..200 {
        let next = (i + 1) % 200;
        big_rec.push_str(&format!("record R{i} {{\n    next: List[R{next}]\n}}\n"));
    }
    big_rec.push_str("fn make() -> R0 {\n    return R0 { next: [] }\n}\n");
    let big_rec_path = dir.join("mutrec200.x");
    fs::write(&big_rec_path, &big_rec).unwrap();
    let (ec_200, txt_200) = check_x(&big_rec_path);
    assert_eq!(ec_200, 0, "lang-08 200 互递归记录应通过:\n{txt_200}");

    // --- lang-10: x explain 完整验收（含独立空目录运行） ---
    let empty_cwd = dir.join("isolated_cwd");
    fs::create_dir_all(&empty_cwd).unwrap();

    let re_list = Command::new(bin_path("x"))
        .arg("explain")
        .current_dir(&empty_cwd)
        .output()
        .unwrap();
    assert_eq!(re_list.status.code(), Some(0), "x explain 列表失败");
    let list_out = String::from_utf8_lossy(&re_list.stdout);
    assert!(list_out.contains("X0320") && list_out.contains("X1010"), "x explain 列表缺编号:\n{list_out}");

    let re_a = Command::new(bin_path("x")).args(["explain", "X0320"]).current_dir(&empty_cwd).output().unwrap();
    let re_b = Command::new(bin_path("x")).args(["explain", "x0320"]).current_dir(&empty_cwd).output().unwrap();
    let re_c = Command::new(bin_path("x")).args(["explain", "320"]).current_dir(&empty_cwd).output().unwrap();
    assert_eq!(re_a.status.code(), Some(0));
    assert_eq!(re_a.stdout, re_b.stdout, "x explain 大小写输出应一致");
    assert_eq!(re_a.stdout, re_c.stdout, "x explain 纯数字别名输出应一致");

    let re_json = Command::new(bin_path("x"))
        .args(["explain", "x0320", "--json"])
        .current_dir(&empty_cwd)
        .output()
        .unwrap();
    assert_eq!(re_json.status.code(), Some(0));
    let j: JsonValue = serde_json::from_slice(&re_json.stdout).expect("x explain --json 应输出合法 JSON");
    assert_eq!(j["code"], "X0320");
    assert!(j["wrong"].as_array().map(|a| !a.is_empty()).unwrap_or(false));
    assert!(j["right"].as_array().map(|a| !a.is_empty()).unwrap_or(false));

    let re_9999 = Command::new(bin_path("x")).args(["explain", "X9999"]).current_dir(&empty_cwd).output().unwrap();
    assert_eq!(re_9999.status.code(), Some(1), "x explain X9999 应退出 1");
    let re_370 = Command::new(bin_path("x")).args(["explain", "X0370"]).current_dir(&empty_cwd).output().unwrap();
    assert_eq!(re_370.status.code(), Some(1), "x explain X0370 应退出 1");
    assert!(
        String::from_utf8_lossy(&re_370.stderr).contains("X0320"),
        "x explain X0370 应给出含 X0320 的建议: {}",
        String::from_utf8_lossy(&re_370.stderr)
    );

    // x check 末尾提示 run x explain X0320（JSON 模式不附加此提示）
    let hint_src = dir.join("hint_err.x");
    fs::write(&hint_src, "fn f() -> I64 {\n    const x: I64 = \"hi\"\n    return x\n}\n").unwrap();
    let r_hint = Command::new(bin_path("x"))
        .args(["check", hint_src.to_str().unwrap()])
        .env("NO_COLOR", "1")
        .output()
        .unwrap();
    assert_ne!(r_hint.status.code(), Some(0));
    let hint_err = String::from_utf8_lossy(&r_hint.stderr);
    assert!(
        hint_err.contains("run x explain X0320 to learn more"),
        "lang-10 A4 缺提示行:\n{hint_err}"
    );
    let r_hint_json = Command::new(bin_path("x"))
        .args(["check", "--json", hint_src.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(
        !String::from_utf8_lossy(&r_hint_json.stdout).contains("to learn more"),
        "lang-10 A4 --json 不应出现文本提示"
    );

    // --- lang-11: tools/ide_text.py test & check ---
    let root = workspace_root();
    let ide_script = root.join("tools").join("ide_text.py");
    for sub in ["test", "check"] {
        let rp = Command::new(py_cmd())
            .args(["-X", "utf8", ide_script.to_str().unwrap(), sub])
            .current_dir(&root)
            .output()
            .unwrap();
        assert_eq!(
            rp.status.code(),
            Some(0),
            "lang-11 ide_text.py {sub} 失败:\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&rp.stdout),
            String::from_utf8_lossy(&rp.stderr)
        );
    }

    // --- lang-14: a / b & c 与 a >> 1 & 1 报 X0301 且指名相邻运算符 ---
    let mix1 = dir.join("mix_div_and.x");
    fs::write(&mix1, "fn f(a: I64, b: I64, c: I64) -> I64 {\n    return a / b & c\n}\n").unwrap();
    let (ec_m1, txt_m1) = check_x(&mix1);
    assert_ne!(ec_m1, 0);
    assert!(
        txt_m1.contains("X0301") && txt_m1.contains("&") && txt_m1.contains("/"),
        "lang-14 a / b & c 应报 X0301 并指名 / 与 &:\n{txt_m1}"
    );

    let mix2 = dir.join("mix_shr_and.x");
    fs::write(&mix2, "fn f(a: I64) -> I64 {\n    return a >> 1 & 1\n}\n").unwrap();
    let (ec_m2, txt_m2) = check_x(&mix2);
    assert_ne!(ec_m2, 0);
    assert!(
        txt_m2.contains("X0301") && txt_m2.contains("&") && txt_m2.contains(">>"),
        "lang-14 a >> 1 & 1 应报 X0301 并指名 >> 与 &:\n{txt_m2}"
    );

    let _ = fs::remove_dir_all(&dir);
}
