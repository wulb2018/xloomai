//! M5 A1–A3 跨平台测试：x tools JSON 结构、文档注释解析与 agent.md 第 2 节全类型 Schema 编码。

use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn x_bin() -> PathBuf {
    let exe = if cfg!(windows) { "x.exe" } else { "x" };
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(exe);
        if p.exists() {
            return p;
        }
    }
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir.join("target").join("debug").join(exe)
}

fn temp_dir(name: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_m5_{}_{}", name, std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

// --- A1 + A2: x tools 结构、stderr 错误分离、文档注释规则 ---

#[test]
fn m5_a1_a2_tools_structure_and_doc_comment_rules() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("a1_a2");

    // 1. 合法文件（含单文件模块名连字符转写、无工具线、preview、effects 顺序、无返回值、文档规则）
    let file = dir.join("01-doc.x");
    let src = r#"/// 外部接口。
interface Ext @1 {
    fn ask(q: String) -> String uses pay
    fn notify(m: String) uses fire
}

/// 坐标类型说明。
record Pt {
    /// 横坐标。
    x: I64
}

/// 第一行中文
/// 第二行中文
///
///
/// hello
/// world
/// See https://example.com
strand Demo @3 {
    need ext: Ext@1

    /// 发送请求。
    /// 详见 https://xloomai.com
    /// p: 参数说明优先于类型说明
    tool run(p: Pt) uses pay, fire {
        const _s = pay ext.ask("a") within 10tok
        log("\{_s}")
        fire ext.notify("\{p.x}")
            compensate none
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

/// 无工具线。
strand Empty @1 {
    weave {
        log("empty")
    }
}
"#;
    // 注意：把 `_s` 改成合法 snake_case `ans`
    let src = src.replace("_s", "ans");
    fs::write(&file, &src).unwrap();

    let out = Command::new(&x).args(["tools"]).arg(&file).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "x tools 应成功:\nstderr={stderr}");
    assert!(stdout.trim_start().starts_with('{') && stdout.contains("\"strands\""));
    // 单文件模块名转写
    assert!(stdout.contains("\"strand\": \"01_2d_doc.Demo\""), "{stdout}");
    assert!(stdout.contains("\"version\": 3"), "{stdout}");
    // 中文直连、ASCII 加空格、多空行合一段、网址不作参数说明
    assert!(
        stdout.contains("第一行中文第二行中文\\n\\nhello world See https://example.com"),
        "线文档合并规则不符:\n{stdout}"
    );
    assert!(
        stdout.contains("详见 https://xloomai.com"),
        "冒号后为 // 的网址应留在工具说明里:\n{stdout}"
    );
    assert!(
        stdout.contains("\"description\": \"参数说明优先于类型说明\""),
        "参数说明应优先于类型说明:\n{stdout}"
    );
    // effects 按 fire、pay 顺序
    assert!(stdout.contains("\"effects\": [\"fire\", \"pay\"]"), "{stdout}");
    // 无返回值工具 output_schema 为 null
    assert!(stdout.contains("\"output_schema\": {\"type\": \"null\"}") || stdout.contains("\"type\": \"null\""), "{stdout}");
    // preview 工具 preview=true
    assert!(stdout.contains("\"preview\": true"), "{stdout}");
    // 无工具线 tools 为空数组
    assert!(stdout.contains("\"strand\": \"01_2d_doc.Empty\"") && stdout.contains("\"tools\": []"), "{stdout}");

    // 2. 有检查错误时退出码 1、stdout 不输出 JSON、诊断在 stderr
    let bad = dir.join("bad.x");
    fs::write(&bad, "fn f() {\n    const x: I64 = \"no\"\n}\n").unwrap();
    let out_bad = Command::new(&x).args(["tools"]).arg(&bad).output().unwrap();
    assert_eq!(out_bad.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out_bad.stdout).trim().is_empty());
    assert!(String::from_utf8_lossy(&out_bad.stderr).contains("X0320"));

    let _ = fs::remove_dir_all(&dir);
}

// --- A3: agent.md 第 2 节全类型 Schema 编码（含精确 I64/U64、Duration、Map、Option、Choice、Result、递归 $defs/$ref） ---

#[test]
fn m5_a3_all_type_schemas_and_recursive_defs() {
    let x = x_bin();
    let dir = temp_dir("a3_schemas");
    let file = dir.join("types_mod.x");
    let src = r#"record Box[T] {
    val: T
}

choice PlainColor {
    red
    green
}

choice Tagged {
    /// 空分支带文档。
    empty
    num(n: I64)
}

distinct UserId = U64

choice ErrA {
    e1
}

choice ErrB {
    e2
}

record Node {
    v: I64
    next: List[Node]
}

/// 全类型编码线。
strand SchemaS @1 {
    /// 全类型参数与返回。
    tool all_types(
        i: I64,
        u: U64,
        f: F64,
        c: Char,
        s: String,
        b: Bytes,
        d: Duration,
        t: Tokens,
        opt: Option[I64],
        ms: Map[String, I64],
        mi: Map[I64, String],
        bx: Box[String],
        pc: PlainColor,
        tg: Tagged,
        uid: UserId,
        tree: Node,
    ) -> Result[I64, ErrA | ErrB | OverBudget] {
        log("\{i},\{u},\{f},\{c},\{s},\{b},\{d},\{t},\{opt},\{bx.val},\{uid.value},\{tree.v}")
        log("\{ms.len()},\{mi.len()}")
        match pc {
            red => log("r")
            green => log("g")
        }
        match tg {
            empty => log("e")
            num(n) => log("\{n}")
        }
        return ok(1)
    }
}
"#;
    fs::write(&file, src).unwrap();

    let out = Command::new(&x).args(["tools"]).arg(&file).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "x tools 失败:\n{stderr}");

    // 精确 I64 / U64 边界
    assert!(stdout.contains("-9223372036854775808") && stdout.contains("9223372036854775807"));
    assert!(stdout.contains("18446744073709551615"));
    // Duration pattern
    assert!(stdout.contains("\"pattern\""), "Duration 应含 pattern:\n{stdout}");
    // Map[String, I64] (additionalProperties) 与 Map[I64, String] (prefixItems)
    assert!(stdout.contains("\"prefixItems\""), "非 String 键的 Map 应使用 prefixItems:\n{stdout}");
    // PlainColor (无数据无文档) -> enum；Tagged -> anyOf
    assert!(stdout.contains("\"enum\": [\"red\", \"green\"]"), "纯枚举选择应为 enum:\n{stdout}");
    assert!(stdout.contains("\"anyOf\""), "带数据/文档的选择与 Option/Result 应为 anyOf:\n{stdout}");
    // Option 不在 required 里
    assert!(!stdout.contains("\"opt\",\n") && !stdout.contains("\"opt\"]"), "Option 参数不应出现在 required 里:\n{stdout}");
    // 递归记录使用 $defs 和 $ref
    assert!(stdout.contains("\"$defs\"") && stdout.contains("\"$ref\""), "递归记录应使用 $defs/$ref:\n{stdout}");
    // Result 错误并集含规范类型名
    assert!(
        stdout.contains("types_mod.ErrA")
            && stdout.contains("types_mod.ErrB")
            && stdout.contains("OverBudget"),
        "Result 错误并集应包含各规范成员:\n{stdout}"
    );

    let _ = fs::remove_dir_all(&dir);
}

// --- F-A-008: 列表元素类型上的限制（List[String len 1..=2]）应保留进 input_schema ---

#[test]
fn m5_f_a_008_list_element_refinement_in_schema() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("f_a_008");
    let file = dir.join("elem_ref.x");
    fs::write(
        &file,
        r#"/// 列表元素限制测试。
strand ElemRef @1 {
    /// 列表元素带长度限制。
    tool run(items: List[String len 1..=2] len 1..=2) -> I64 {
        return items.len()
    }
}
"#,
    )
    .unwrap();

    let out = Command::new(&x).args(["tools"]).arg(&file).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert_eq!(out.status.code(), Some(0), "x tools 失败:\n{stderr}");
    assert!(
        stdout.contains("\"minLength\": 1") && stdout.contains("\"maxLength\": 2"),
        "F-A-008: List[String len 1..=2] 的元素限制被丢弃:\n{stdout}"
    );
    let _ = fs::remove_dir_all(&dir);
}

// --- F-A-009: x lower 浮点一元负号（return -1.0）不应错误降级为 0.0 ---

#[test]
fn m5_f_a_009_unary_neg_float_lowering() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("f_a_009");
    let file = dir.join("neg_float.x");
    let out_dir = dir.join("out");
    fs::write(
        &file,
        r#"/// 浮点一元负号测试。
strand NegFloat @1 {
    /// 返回 -1.0。
    tool neg_one() -> F64 {
        return -1.0
    }
}
"#,
    )
    .unwrap();

    let out = Command::new(&x)
        .args(["lower"])
        .arg(&file)
        .args(["--out"])
        .arg(&out_dir)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "x lower 失败:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let xir = fs::read_to_string(out_dir.join("neg_float.NegFloat.xir")).unwrap();
    let fn_start = xir.find("func @neg_float.NegFloat.neg_one(").expect("neg_one function in XIR");
    let fn_body = &xir[fn_start..xir[fn_start..].find('}').map(|i| fn_start + i + 1).unwrap_or(xir.len())];
    assert!(
        fn_body.contains("fneg") || fn_body.contains("-1.0") || fn_body.contains("fsub"),
        "F-A-009: return -1.0 不应被降级成 0.0:\n{fn_body}"
    );
    let _ = fs::remove_dir_all(&dir);
}
