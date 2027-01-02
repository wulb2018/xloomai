//! R15 lang-05 与 lang-15 验收测试（tester_a）：
//! - lang-05：记录私有字段（模块内外、JSON/工具/远程接口三边界、private 语境词）、
//!   复合值比较与排序（Bool/Bytes/List/Option/record/choice/递归/长列表末项不同/NaN 破同序）、
//!   Map/BigInt/Decimal 禁用 Order 报错、纯选择 Type.all()
//! - lang-15：跨模块常量求值作用域隔离（6 种遮挡 × 函数/工具/wait 循环）、x help 顺序与 x explain X0314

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
    let dir = std::env::temp_dir().join(format!("x_r15_l05_l15_{tag}_{pid}_{n}"));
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

// ============================================================================
// lang-05 A1–A4: 记录私有字段、同模块跨文件、JSON/工具/远程接口三边界、private 语境词
// ============================================================================

#[test]
fn r15_lang05_private_fields_and_boundaries() {
    let dir = temp_dir("l05_priv");

    // 1) A2 + A1 合法跨模块操作 + A4 private 语境词
    let pkg = dir.join("app");
    fs::create_dir_all(pkg.join("acct")).unwrap();
    fs::write(pkg.join("x.pack"), "pack bankapp @1.0.0\n").unwrap();
    fs::write(
        pkg.join("acct").join("types.x"),
        r#"/// 账户记录，balance 为私有字段。
pub record Account {
    /// 户名。
    name: String
    /// 余额（模块私有）。
    private balance: I64 = 0
}

/// 构造账户。
pub fn open(name: String, initial: I64) -> Account {
    return Account { name: name, balance: initial }
}
"#,
    )
    .unwrap();
    // A2: 同模块第二个文件可直接构造、读写、解构私有字段
    fs::write(
        pkg.join("acct").join("ops.x"),
        r#"/// 同模块跨文件读写与解构私有字段。
pub fn bump_and_read(a: Account) -> I64 {
    var copy_a = Account { name: a.name, balance: a.balance }
    set copy_a.balance = copy_a.balance + 1
    const Account { name: _, balance } = copy_a
    return balance
}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use bankapp.acct

/// A4: private 可作字段名和变量名。
record Flag {
    private: Bool
}

fn smallest[T: Order](a: T, b: T) -> T {
    if a < b {
        return a
    }
    return b
}

/// 账户验证线。
strand Demo @1 {
    /// A1/A2/A4 综合正例：模块外解构公开字段+..、排序含私有字段记录、传泛型 Order。
    tool run() -> String {
        const a1 = acct.open(name: "bob", initial: 12)
        const a2 = acct.open(name: "ada", initial: 50)
        const bumped = acct.bump_and_read(a1)
        const acct.Account { name, .. } = a1
        const ordered = [a1, a2].sorted()
        const sm = smallest(a: a1, b: a2)
        const private = true
        const fl = Flag { private: private }
        return "\{bumped}|\{name}|\{ordered[0].name}:\{ordered[1].name}|\{sm.name}|\{fl.private}"
    }
}
"#,
    )
    .unwrap();

    let out_dir = dir.join("out_ok");
    build_x(&pkg, &out_dir);
    let r_ok = Command::new(bin_path("xhost"))
        .args([
            out_dir.join("bankapp.Demo.xs").to_str().unwrap(),
            "--call-json",
            "1.run={}",
        ])
        .output()
        .unwrap();
    assert_eq!(r_ok.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&r_ok.stderr));
    let out_ok = String::from_utf8_lossy(&r_ok.stdout);
    assert!(
        out_ok.contains("13|bob|ada:bob|ada|true"),
        "lang-05 A1/A2/A4 输出不对: {out_ok}"
    );

    // 2) A1 & A3 跨模块全部非法入口（单独子包逐一验证精准错误码与不泄露私有名）
    let neg_cases: &[(&str, &str, &[&str], &[&str])] = &[
        (
            "read_priv",
            "use bankapp.acct\nfn f() -> I64 {\n    const a = acct.open(name: \"a\", initial: 1)\n    return a.balance\n}\n",
            &["X0171"],
            &[],
        ),
        (
            "write_priv",
            "use bankapp.acct\nfn f() {\n    var a = acct.open(name: \"a\", initial: 1)\n    set a.balance = 2\n}\n",
            &["X0171"],
            &[],
        ),
        (
            "ctor_priv",
            "use bankapp.acct\nfn f() -> acct.Account {\n    return acct.Account { name: \"a\", balance: 1 }\n}\n",
            &["X0171"],
            &[],
        ),
        (
            "ctor_default_priv",
            "use bankapp.acct\nfn f() -> acct.Account {\n    return acct.Account { name: \"a\" }\n}\n",
            &["X0171"],
            &[],
        ),
        (
            "update_priv",
            "use bankapp.acct\nfn f() -> acct.Account {\n    const a = acct.open(name: \"a\", initial: 1)\n    return acct.Account { name: \"b\", ..a }\n}\n",
            &["X0171"],
            &[],
        ),
        (
            "unpack_priv",
            "use bankapp.acct\nfn f() -> I64 {\n    const a = acct.open(name: \"a\", initial: 1)\n    const acct.Account { name: _, balance } = a\n    return balance\n}\n",
            &["X0171"],
            &[],
        ),
        (
            "unpack_missing_dots_no_leak",
            "use bankapp.acct\nfn f() -> String {\n    const a = acct.open(name: \"a\", initial: 1)\n    const acct.Account { name } = a\n    return name\n}\n",
            &["X0314"],
            &["balance"],
        ),
        (
            "json_decode_priv",
            "use std.json\nuse bankapp.acct\nfn f() -> Result[acct.Account, json.JsonErr] {\n    return json.decode[acct.Account](\"{}\")\n}\n",
            &["X0360", "has the private field"],
            &[],
        ),
        (
            "json_decode_strict_priv",
            "use std.json\nuse bankapp.acct\nfn f() -> Result[acct.Account, json.JsonErr] {\n    return json.decode_strict[acct.Account](\"{}\")\n}\n",
            &["X0360", "has the private field"],
            &[],
        ),
        (
            "json_encode_priv",
            "use std.json\nuse bankapp.acct\nfn f() -> String {\n    const a = acct.open(name: \"a\", initial: 1)\n    return json.encode(a)\n}\n",
            &["X0360", "has the private field"],
            &[],
        ),
        (
            "tool_param_priv",
            "use bankapp.acct\n/// 线。\nstrand S @1 {\n    /// 工具。\n    tool bad(xs: List[acct.Account]) -> I64 {\n        return xs.len()\n    }\n}\n",
            &["X0409", "has the private field"],
            &[],
        ),
        (
            "tool_return_priv",
            "use bankapp.acct\n/// 线。\nstrand S @1 {\n    /// 工具。\n    tool bad() -> acct.Account {\n        return acct.open(name: \"a\", initial: 1)\n    }\n}\n",
            &["X0409", "has the private field"],
            &[],
        ),
        (
            "remote_iface_priv",
            "use bankapp.acct\n/// 远程接口。\ninterface Api @1 remote {\n    /// 发送。\n    fn send(a: acct.Account) -> I64\n}\n",
            &["X0492", "has the private field"],
            &[],
        ),
    ];

    for (tag, code, must_have, must_not_have) in neg_cases {
        let p = dir.join(format!("neg_{tag}"));
        fs::create_dir_all(p.join("acct")).unwrap();
        fs::write(p.join("x.pack"), "pack bankapp @1.0.0\n").unwrap();
        fs::copy(pkg.join("acct").join("types.x"), p.join("acct").join("types.x")).unwrap();
        fs::write(p.join("main.x"), code).unwrap();
        let (ec, txt) = check_x(&p);
        assert_ne!(ec, 0, "lang-05 {tag} 应报错，实际通过:\n{txt}");
        for w in *must_have {
            assert!(txt.contains(w), "lang-05 {tag} 缺少 {w}:\n{txt}");
        }
        for bad in *must_not_have {
            assert!(!txt.contains(bad), "lang-05 {tag} 不应泄露私有字段名 `{bad}`:\n{txt}");
        }
    }

    // A4: 选择分支参数写 private 报 X0020；x fmt 把多余空格压成一个
    let bad_ch = dir.join("bad_choice_priv.x");
    fs::write(&bad_ch, "choice Bad {\n    one(private n: I64)\n}\n").unwrap();
    let (ec_ch, txt_ch) = check_x(&bad_ch);
    assert_ne!(ec_ch, 0);
    assert!(txt_ch.contains("X0020"), "lang-05 A4 choice payload private 应报 X0020:\n{txt_ch}");

    let fmt_p = dir.join("fmt_priv.x");
    fs::write(&fmt_p, "record R {\n    private   x: I64\n    private: Bool\n}\n").unwrap();
    let rf = Command::new(bin_path("x")).args(["fmt", fmt_p.to_str().unwrap()]).output().unwrap();
    assert_eq!(rf.status.code(), Some(0));
    let formatted = fs::read_to_string(&fmt_p).unwrap();
    assert!(
        formatted.contains("private x: I64") && formatted.contains("private: Bool"),
        "lang-05 A4 fmt 结果不对:\n{formatted}"
    );

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// lang-05 A5, A7, A9, A10, A12: 复合值比较、长列表末项不同、NaN 排序、Map/BigInt/Decimal、Type.all()
// ============================================================================

#[test]
fn r15_lang05_compound_ordering_nan_deep_and_choice_all() {
    let dir = temp_dir("l05_ord");
    let src = dir.join("ord.x");
    fs::write(
        &src,
        r#"use std.math

record Pair {
    first: I64
    second: String
}

choice Tag {
    none_v
    num(n: I64)
    pair(p: Pair)
}

record Node {
    v: I64
    next: List[Node]
}

record Score {
    val: F64
    id: I64
}

choice Color {
    red
    green
    blue
}

choice Custom {
    all
    other
}

fn gen_lt[T: Order](a: T, b: T) -> Bool {
    return a < b
}

fn run_core() -> String {
    // A5: Bool, Bytes, List（含前缀与 200 项长列表仅最后一项不同）, Option, record, choice, 递归 record
    const b_ok = (false < true) and (not (true < false)) and (false <= false) and (true >= false)
    const by_ok = (Bytes.of([1, 2]) < Bytes.of([1, 2, 0])) and (Bytes.of([1, 3]) > Bytes.of([1, 2, 9]))
    const opt_a: Option[I64] = none
    const opt_b: Option[I64] = some(-999)
    const opt_ok = (opt_a < opt_b) and (some(1) < some(2))

    var long1: List[I64] = []
    var long2: List[I64] = []
    for i in 0..200 {
        long1.push(i)
        long2.push(i)
    }
    long1.push(1)
    long2.push(2)
    const long_ok = (long1 < long2) and (not (long2 < long1)) and (long1 <= long2) and (long2 > long1)

    const p1 = Pair { first: 1, second: "a" }
    const p2 = Pair { first: 1, second: "b" }
    const p3 = Pair { first: 2, second: "a" }
    const rec_ok = (p1 < p2) and (p2 < p3) and gen_lt(a: p1, b: p3)
    const ch_ok = (Tag.none_v < Tag.num(0)) and (Tag.num(99) < Tag.pair(p1)) and (Tag.pair(p1) < Tag.pair(p2))

    const n1 = Node { v: 1, next: [Node { v: 2, next: [] }] }
    const n2 = Node { v: 1, next: [Node { v: 3, next: [] }] }
    const n_ok = (n1 < n2) and (math.min(a: n2, b: n1) == n1) and (math.max(a: n1, b: n2) == n2)

    // A7: NaN 在记录里按不同次序打乱排序均稳定把 NaN 排在最后，并由第二字段破同序
    const nan1 = math.sqrt(-1.0)
    const nan2 = math.sqrt(-2.0)
    const s0 = Score { val: -5.0, id: 0 }
    const s1 = Score { val: 1.0, id: 1 }
    const s2 = Score { val: 2.0, id: 2 }
    const s3 = Score { val: nan1, id: 3 }
    const s4 = Score { val: nan2, id: 4 }
    const perm_a = [s4, s2, s3, s0, s1].sorted()
    const perm_b = [s3, s1, s4, s2, s0].sorted()
    const perm_c = [s2, s4, s0, s3, s1].sorted()
    var ids_a = ""
    for item in perm_a {
        set ids_a = "\{ids_a}\{item.id}"
    }
    var ids_b = ""
    for item in perm_b {
        set ids_b = "\{ids_b}\{item.id}"
    }
    var ids_c = ""
    for item in perm_c {
        set ids_c = "\{ids_c}\{item.id}"
    }
    const nan_scalar_ok = (not (nan1 < 1.0)) and (not (nan1 > 1.0)) and (not (s3 == s3))

    // A10: Color.all() 按声明次序返回独立列表；Custom.all 分支优先
    var c1 = Color.all()
    c1.push(Color.red)
    const c2 = Color.all()
    const c_order_ok = (c2.len() == 3) and (c2[0] == Color.red) and (c2[1] == Color.green) and (c2[2] == Color.blue) and (c1.len() == 4)
    const custom_ok = (Custom.all == Custom.all) and (Custom.all != Custom.other)

    return "\{b_ok}:\{by_ok}:\{opt_ok}:\{long_ok}:\{rec_ok}:\{ch_ok}:\{n_ok}|\{ids_a}:\{ids_b}:\{ids_c}:\{nan_scalar_ok}|\{c_order_ok}:\{custom_ok}"
}

/// 排序与 all 验证线。
strand Demo @1 {
    /// 普通函数入口。
    tool via_fn() -> String {
        return run_core()
    }

    /// 跨 wait 循环入口。
    tool delayed() -> String {
        var last = ""
        for _ in 0..2 {
            wait 1ms
            set last = run_core()
        }
        return last
    }
}
"#,
    )
    .unwrap();
    let out_dir = dir.join("out");
    build_x(&src, &out_dir);
    let xs = out_dir.join("ord.Demo.xs");
    let want = "true:true:true:true:true:true:true|01234:01234:01234:true|true:true";
    for call in ["1.via_fn={}", "1.delayed={}"] {
        let r = Command::new(bin_path("xhost"))
            .args([xs.to_str().unwrap(), "--call-json", call])
            .output()
            .unwrap();
        assert_eq!(r.status.code(), Some(0), "lang-05 {call} stderr={}", String::from_utf8_lossy(&r.stderr));
        let out = String::from_utf8_lossy(&r.stdout);
        assert!(out.contains(want), "lang-05 {call} 输出不符:\ngot:  {out}\nwant: {want}");
    }

    // A9, A10, A12 静态反例
    let negatives: &[(&str, &str, &[&str])] = &[
        (
            "map_field_order",
            "record Bag {\n    tags: Map[String, I64]\n}\nfn f(a: Bag, b: Bag) -> Bool {\n    return a < b\n}\n",
            &["X0322", "tags", "Map"],
        ),
        (
            "bigint_order",
            "use std.bigint\nfn f(a: bigint.BigInt, b: bigint.BigInt) -> Bool {\n    return a < b\n}\n",
            &["X0322", "compare"],
        ),
        (
            "decimal_in_record_order",
            "use std.decimal\nrecord Price {\n    amt: decimal.Decimal\n}\nfn f(xs: List[Price]) -> List[Price] {\n    return xs.sorted()\n}\n",
            &["X0322", "compare"],
        ),
        (
            "choice_with_data_all",
            "choice WithData {\n    a(n: I64)\n}\nfn f() -> List[WithData] {\n    return WithData.all()\n}\n",
            &["X0330"],
        ),
        (
            "choice_generic_all",
            "choice Gen[T] {\n    only\n}\nfn f() -> List[Gen[I64]] {\n    return Gen.all()\n}\n",
            &["X0330"],
        ),
        (
            "choice_all_no_parens",
            "choice Color {\n    red\n    blue\n}\nfn f() -> List[Color] {\n    return Color.all\n}\n",
            &["X0331"],
        ),
    ];
    for (tag, code, wants) in negatives {
        let p = dir.join(format!("bad_{tag}.x"));
        fs::write(&p, code).unwrap();
        let (ec, txt) = check_x(&p);
        assert_ne!(ec, 0, "lang-05 {tag} 应报错:\n{txt}");
        for w in *wants {
            assert!(txt.contains(w), "lang-05 {tag} 缺少 {w}:\n{txt}");
        }
    }

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// lang-15 A1–A4, A6: 跨模块常量求值作用域隔离与 x help / x explain X0314
// ============================================================================

#[test]
fn r15_lang15_const_scope_isolation_and_help_explain() {
    let dir = temp_dir("l15");
    let pkg = dir.join("app");
    fs::create_dir_all(pkg.join("limits")).unwrap();
    fs::create_dir_all(pkg.join("mid")).unwrap();
    fs::create_dir_all(pkg.join("endval")).unwrap();
    fs::write(pkg.join("x.pack"), "pack const15 @1.0.0\n").unwrap();
    fs::write(
        pkg.join("limits").join("limits.x"),
        "const step: I64 = 3\n/// 应恒为 6。\npub const total: I64 = step * 2\n",
    )
    .unwrap();
    fs::write(
        pkg.join("mid").join("mid.x"),
        "use const15.limits\nconst step: I64 = 1\n/// 应恒为 7。\npub const total: I64 = limits.total + step\n",
    )
    .unwrap();
    fs::write(
        pkg.join("endval").join("endval.x"),
        "use const15.mid\nconst step: I64 = 2\n/// 应恒为 9。\npub const total: I64 = mid.total + step\n",
    )
    .unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use const15.limits
use const15.endval

fn via_local() -> I64 {
    const step: I64 = 10
    const score = (limits.total * 10000) + (endval.total * 100) + step
    return score
}

fn via_param(step: I64) -> I64 {
    return (limits.total * 10000) + (endval.total * 100) + step
}

fn via_for() -> I64 {
    var out = 0
    for step in [10] {
        set out = (limits.total * 10000) + (endval.total * 100) + step
    }
    return out
}

fn via_lambda() -> I64 {
    const xs = [10].map(|step| (limits.total * 10000) + (endval.total * 100) + step)
    return xs[0]
}

fn via_match() -> I64 {
    return match some(10) {
        some(step) => (limits.total * 10000) + (endval.total * 100) + step
        none => 0
    }
}

fn via_if_const() -> I64 {
    var out = 0
    if const step = some(10) {
        set out = (limits.total * 10000) + (endval.total * 100) + step
    }
    return out
}

fn check_all_six() -> String {
    const step: I64 = 10
    const s_local = via_local()
    const s_param = via_param(10)
    const s_for = via_for()
    const s_lam = via_lambda()
    const s_arm = via_match()
    const s_if = via_if_const()
    // A4: 取完跨模块常量后再读调用方自己的 step 仍是 10
    const chk = limits.total + endval.total
    const after_step = if chk == 15 { step } else { -1 }
    return "\{s_local}|\{s_param}|\{s_for}|\{s_lam}|\{s_arm}|\{s_if}|\{after_step}"
}

/// 常量作用域验证线。
strand Demo @1 {
    /// 普通函数入口。
    tool via_fn() -> String {
        return check_all_six()
    }

    /// 带 wait 的循环入口。
    tool delayed() -> String {
        var res = ""
        for _ in 0..2 {
            wait 1ms
            set res = check_all_six()
            wait 1ms
        }
        return res
    }
}
"#,
    )
    .unwrap();

    let out_dir = dir.join("out");
    build_x(&pkg, &out_dir);
    let xs = out_dir.join("const15.Demo.xs");
    let want = "60910|60910|60910|60910|60910|60910|10";
    for call in ["1.via_fn={}", "1.delayed={}"] {
        let r = Command::new(bin_path("xhost"))
            .args([xs.to_str().unwrap(), "--call-json", call])
            .output()
            .unwrap();
        assert_eq!(r.status.code(), Some(0), "lang-15 {call} stderr={}", String::from_utf8_lossy(&r.stderr));
        let out = String::from_utf8_lossy(&r.stdout);
        assert!(out.contains(want), "lang-15 {call} 输出不符:\ngot:  {out}\nwant: {want}");
    }

    // A6: x help 中 check 连续、explain 在 check 之后；x explain X0314 含空范围与记录漏字段两对示例
    let rh = Command::new(bin_path("x")).arg("help").output().unwrap();
    assert_eq!(rh.status.code(), Some(0));
    let help_txt = format!(
        "{}{}",
        String::from_utf8_lossy(&rh.stdout),
        String::from_utf8_lossy(&rh.stderr)
    );
    let check_pos = help_txt.find("x check").expect("x help 应含 x check");
    let explain_pos = help_txt.find("x explain").expect("x help 应含 x explain");
    assert!(check_pos < explain_pos, "lang-15 A6 explain 应在 check 之后:\n{help_txt}");

    let re = Command::new(bin_path("x")).args(["explain", "X0314"]).output().unwrap();
    assert_eq!(re.status.code(), Some(0));
    let ex_txt = String::from_utf8_lossy(&re.stdout);
    assert!(
        ex_txt.contains("..") && ex_txt.to_ascii_lowercase().contains("field"),
        "lang-15 A6 x explain X0314 应涵盖空范围与记录漏字段:\n{ex_txt}"
    );

    let _ = fs::remove_dir_all(&dir);
}
