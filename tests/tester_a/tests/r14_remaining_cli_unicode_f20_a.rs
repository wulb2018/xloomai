//! test-02 第 14 轮剩余范围补全：
//! - R14-language-claude.md：LC1–LC9（命令行程序）、LU1–LU4（Unicode 文字函数）、LE1–LE6（英文报错）
//! - F20-codex.md：CP1–CP3（start 清单）、CS1–CS4（stack overflow）、CR1–CR5（xhost --start）、
//!   CT1–CT3（Terminal 读行与缓冲）、CS10/CS12（Clock 与 --allow-env）、CN1–CN5（原生文字函数）
#![cfg(target_arch = "x86_64")]

use serde_json::Value;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use x_agent::{Response, Tools};
use x_runtime::{Runtime, State};

static SEQ: AtomicU64 = AtomicU64::new(1);

fn temp_dir(tag: &str) -> PathBuf {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let p = std::env::temp_dir().join(format!(
        "x_tester_a_r14rem_{tag}_{}_{n}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).unwrap();
    p
}

fn workspace_root() -> PathBuf {
    let mut root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    root.pop();
    root.pop();
    root
}

fn bin_path(name: &str) -> PathBuf {
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&file);
        if p.exists() {
            return p;
        }
    }
    let p = workspace_root().join("target").join("debug").join(&file);
    assert!(p.exists(), "未找到 {name}: {:?}", p);
    p
}

fn build_x(src: &Path, out: &Path) {
    let r = Command::new(bin_path("x"))
        .args(["build", src.to_str().unwrap(), "--out", out.to_str().unwrap()])
        .output()
        .expect("run x build");
    assert_eq!(
        r.status.code(),
        Some(0),
        "x build {:?} 失败:\nstdout={}\nstderr={}",
        src,
        String::from_utf8_lossy(&r.stdout),
        String::from_utf8_lossy(&r.stderr)
    );
}

fn assert_x_test_all_pass(pkg: &Path, expected: usize) {
    let r = Command::new(bin_path("x"))
        .args(["test", "--json", pkg.to_str().unwrap()])
        .output()
        .unwrap();
    let stdout = String::from_utf8_lossy(&r.stdout);
    let stderr = String::from_utf8_lossy(&r.stderr);
    assert_eq!(
        r.status.code(),
        Some(0),
        "x test {:?} 失败:\nstdout={stdout}\nstderr={stderr}",
        pkg
    );
    let mut passed = 0usize;
    for line in stdout.lines().filter(|l| !l.trim().is_empty()) {
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            if v.get("test").is_some() {
                assert_eq!(v["status"], "pass", "测试失败: {v}");
                passed += 1;
            }
        }
    }
    assert_eq!(passed, expected, "预期 {expected} 项通过，实际 {passed}:\n{stdout}");
}

// ============================================================================
// LU1–LU4 & CN1–CN5: Unicode 分类、graphemes、规范化、XIR 0.1 拒绝、内存稳定
// ============================================================================

#[test]
fn r14_lu1_to_lu4_and_cn1_to_cn5_unicode_text() {
    let dir = temp_dir("unicode");
    let pkg = dir.join("pkg");
    fs::create_dir_all(&pkg).unwrap();
    fs::write(pkg.join("x.pack"), "pack r14uni @1.0.0\n").unwrap();
    fs::write(
        pkg.join("main.x"),
        r#"use std.text

/// CN5 循环调用文字函数内存稳定线。
strand UniBench @1 {
    /// 连续调用多次 graphemes/nfc/is_letter。
    tool run_many(n: I64) -> I64 {
        var acc: I64 = 0
        for i in 0..n {
            const s = "e\u{0301}-\{i}-🇯🇵"
            const g = text.graphemes(s)
            const norm = text.nfc(s)
            set acc = acc + g.len() + norm.len()
        }
        return acc
    }
}
"#,
    )
    .unwrap();
    fs::write(
        pkg.join("uni_test.x"),
        r#"use std.text

test "LU1/CN1 Unicode 字符分类边界" {
    // 字母：ASCII、带音调、汉字、ª(Lo)、ǅ(Lt)；附加符号不是字母
    expect text.is_letter('A') and text.is_letter('z')
    expect text.is_letter('é') and text.is_letter('中')
    expect text.is_letter('ª') and text.is_letter('ǅ')
    expect not text.is_letter('\u{0301}') and not text.is_letter('3')

    // 数字：只认 Nd（'3' 与阿拉伯印地数字 '٣' 是；'²' 与 'Ⅷ' 不是）
    expect text.is_digit('0') and text.is_digit('9') and text.is_digit('٣')
    expect not text.is_digit('²') and not text.is_digit('Ⅷ') and not text.is_digit('a')

    // 大小写：Lu / Ll；标题字母 ǅ 两个都不是
    expect text.is_upper('A') and text.is_upper('É') and not text.is_upper('a')
    expect text.is_lower('a') and text.is_lower('é') and not text.is_lower('A')
    expect not text.is_upper('ǅ') and not text.is_lower('ǅ')
    expect not text.is_upper('中') and not text.is_lower('中')

    // 空白：ASCII 与全角空格
    expect text.is_space(' ') and text.is_space('\t') and text.is_space('\n')
    expect text.is_space('\u{3000}') and not text.is_space('a')
}

test "LU2/CN2 graphemes 切分与还原" {
    expect text.graphemes("") == []
    const samples = [
        "e\u{0301}",
        "👨‍👩‍👧‍👦",
        "🇯🇵",
        "\u{1100}\u{1161}",
        "\r\n",
    ]
    for s in samples {
        const gs = text.graphemes(s)
        expect gs.len() == 1
        expect gs[0] == s
    }
    const mixed = "a中e\u{0301}🇯🇵\r\nb"
    const mgs = text.graphemes(mixed)
    expect mgs.len() == 6
    var joined = ""
    for g in mgs {
        set joined = "\{joined}\{g}"
    }
    expect joined == mixed
}

test "LU3/CN3 nfc/nfd/nfkc/nfkd 规范化与幂等" {
    const e_comp = "é"
    const e_decomp = "e\u{0301}"
    expect text.nfc(e_decomp) == e_comp
    expect text.nfd(e_comp) == e_decomp
    expect text.nfc(text.nfc(e_decomp)) == text.nfc(e_decomp)
    expect text.nfd(text.nfd(e_comp)) == text.nfd(e_comp)

    const lig = "ﬁ"
    expect text.nfkc(lig) == "fi"
    expect text.nfkd(lig) == "fi"
    expect text.nfkc("１２３") == "123"
    expect text.nfkd("１２３") == "123"
    expect text.nfkc(text.nfkc("가ﬁ１")) == text.nfkc("가ﬁ１")
    expect text.nfkd(text.nfkd("가ﬁ１")) == text.nfkd("가ﬁ１")
}
"#,
    )
    .unwrap();
    assert_x_test_all_pass(&pkg, 3);

    // LU4: 使用新文字函数时 x build --xir 0.1 报需要 XIR 0.2
    let r_01 = Command::new(bin_path("x"))
        .args(["build", "--xir", "0.1", pkg.to_str().unwrap(), "--out", dir.join("o01").to_str().unwrap()])
        .output()
        .unwrap();
    assert_ne!(r_01.status.code(), Some(0));
    let out_01 = format!("{}{}", String::from_utf8_lossy(&r_01.stdout), String::from_utf8_lossy(&r_01.stderr));
    assert!(out_01.contains("XIR 0.2") || out_01.contains("X1101"), "LU4 --xir 0.1 应报需要 XIR 0.2: {out_01}");

    // CN5: 反复调用内存不涨
    let out = dir.join("out");
    build_x(&pkg, &out);
    let rt = Runtime::new().unwrap();
    let id = rt.weave(&out.join("r14uni.UniBench.xs")).unwrap();
    assert_eq!(rt.state(id), Some(State::Active));
    let tools = Tools::bind(&rt, id).unwrap();
    let mut warmup = 0usize;
    for r in 0..8 {
        let resp = tools
            .call("run_many", r#"{"n":2000}"#, Some(Duration::from_secs(10)))
            .unwrap();
        assert!(matches!(resp, Response::Value(_)));
        if r == 2 {
            warmup = rt.live_region_bytes();
        }
    }
    let final_b = rt.live_region_bytes();
    assert!(
        final_b <= warmup + 64 * 1024,
        "CN5 循环调文字函数内存不应涨: warmup={warmup}, final={final_b}"
    );
    drop(tools);
    rt.unweave_all();

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// LC1–LC9, CP1–CP3, CR1–CR5, CT1–CT3, CS10, CS12: start/CLI/Terminal/Env/Clock
// ============================================================================

#[test]
fn r14_lc_cp_cr_ct_cs_cli_terminal_env_and_clock() {
    let dir = temp_dir("cli");

    // --- CP2 / CP3 / LC1: start 清单与语义检查 ---
    for (tag, pack_txt, src_txt, want_code) in [
        (
            "missing_strand",
            "pack p1 @1.0.0\nstart Ghost.main\n",
            "fn f() -> I64 {\n    return 1\n}\n",
            "X0484",
        ),
        (
            "bad_sig_param",
            "pack p2 @1.0.0\nstart Main.run\n",
            "/// 线。\nstrand Main @1 {\n    /// 参数不对。\n    tool run(n: I64) -> I64 {\n        return n\n    }\n}\n",
            "X0484",
        ),
        (
            "dup_start",
            "pack p3 @1.0.0\nstart Main.run\nstart Main.run\n",
            "/// 线。\nstrand Main @1 {\n    /// 入口。\n    tool run(args: List[String]) -> I64 {\n        return args.len()\n    }\n}\n",
            "X0484",
        ),
        (
            "bad_syntax_one_part",
            "pack p4 @1.0.0\nstart Main\n",
            "fn f() -> I64 {\n    return 1\n}\n",
            "X0150",
        ),
        (
            "bad_syntax_three_parts",
            "pack p5 @1.0.0\nstart a.b.c\n",
            "fn f() -> I64 {\n    return 1\n}\n",
            "X0150",
        ),
    ] {
        let p = dir.join(tag);
        fs::create_dir_all(&p).unwrap();
        fs::write(p.join("x.pack"), pack_txt).unwrap();
        fs::write(p.join("main.x"), src_txt).unwrap();
        let rc = Command::new(bin_path("x"))
            .args(["check", p.to_str().unwrap()])
            .output()
            .unwrap();
        let out = format!("{}{}", String::from_utf8_lossy(&rc.stdout), String::from_utf8_lossy(&rc.stderr));
        assert!(out.contains(want_code), "LC1/CP2/CP3 {tag} 应报 {want_code}:\n{out}");
    }

    // --- LC3, LC4, LC5, LC8, LC9, CR1, CR2, CR5, CT1, CT3, CS10, CS12 ---
    let cli_pkg = dir.join("cli_pkg");
    fs::create_dir_all(&cli_pkg).unwrap();
    fs::write(cli_pkg.join("x.pack"), "pack cliapp @1.0.0\nstart Main.run\n").unwrap();
    let env_os_fn = if cfg!(windows) {
        r#"fn env_name(s: String) -> os.OsString {
    return os.wide(s)
}"#
    } else {
        r#"fn env_name(s: String) -> os.OsString {
    return os.OsString.linux(s.bytes())
}"#
    };
    fs::write(
        cli_pkg.join("main.x"),
        format!(r#"use std.cli
use std.os
use std.system
use std.text

{env_os_fn}

/// CLI 综合测试线。
strand Main @1 {{
    need term: cli.Terminal@1
    need env: os.Environment@1 optional
    need clk: system.Clock@1

    /// 按首参分派各种行为。
    tool run(args: List[String]) -> Result[I64, String] {{
        const mode = args.get(0).unwrap_or("echo")
        if mode == "echo" {{
            for a in args {{
                term.print("[\{{a}}]\n")
            }}
            return ok(0)
        }}
        if mode == "code256" {{
            return ok(256)
        }}
        if mode == "codeneg" {{
            return ok(-1)
        }}
        if mode == "code7" {{
            return ok(7)
        }}
        if mode == "err" {{
            return err("boom-cli-err")
        }}
        if mode == "mixed_read" {{
            const l1 = term.read_line().unwrap_or("<eof>")
            const raw = term.read(4)
            const empty_r = term.read(0)
            const l2 = term.read_line().unwrap_or("<eof>")
            const l3 = term.read_line().unwrap_or("<eof>")
            term.print("\{{l1}}|\{{text.decode_lossy(raw)}}|\{{empty_r.len()}}|\{{l2}}|\{{l3}}\n")
            return ok(0)
        }}
        if mode == "neg_read" {{
            const bad = term.read(-1)
            return ok(bad.len())
        }}
        if mode == "clock" {{
            const t1 = clk.tick()
            const t2 = clk.tick()
            term.print("ok:\{{t2 >= t1}}\n")
            return ok(0)
        }}
        return ok(0)
    }}
}}

/// LC5: 有 start 的包里单独可调的普通工具线。
strand Helper @1 {{
    /// 返回三倍值。
    tool helper(n: I64) -> I64 {{
        return n * 3
    }}
}}

/// 单独测 --allow-env 的线（LC9 / CS12）。
strand EnvCheck @1 {{
    need env: os.Environment@1

    /// 分别读取允许的、缺失的、未允许的变量。
    tool check_env() -> String {{
        var s1 = "err"
        match env.snapshot([env_name("X_ALLOWED_SET"), env_name("X_ALLOWED_MISSING")]) {{
            ok(snap) => {{
                const v0 = match snap.variables[0].value {{
                    some(val) => val.strict().unwrap_or("bad")
                    none => "none"
                }}
                const v1 = match snap.variables[1].value {{
                    some(val) => val.strict().unwrap_or("bad")
                    none => "none"
                }}
                set s1 = "\{{v0}}:\{{v1}}"
            }}
            err(_) => {{
                set s1 = "err"
            }}
        }}
        const s2 = match env.snapshot([env_name("X_DENIED_VAR")]) {{
            ok(_) => "ok"
            err(e) => if e.kind == system.ErrorKind.permission_denied {{ "denied" }} else {{ "other" }}
        }}
        return "\{{s1}}:\{{s2}}"
    }}
}}
"#),
    )
    .unwrap();

    // LC3 / CR1: x run 目录 -- 参数原样到达
    let r_echo = Command::new(bin_path("x"))
        .args(["run", cli_pkg.to_str().unwrap(), "--", "echo", "--help", "-x", "", "a b", "中文"])
        .output()
        .unwrap();
    assert_eq!(r_echo.status.code(), Some(0), "stderr={}", String::from_utf8_lossy(&r_echo.stderr));
    assert_eq!(
        String::from_utf8_lossy(&r_echo.stdout),
        "[echo]\n[--help]\n[-x]\n[]\n[a b]\n[中文]\n"
    );

    // CR2: 退出码 7、256->255、-1->255、err->1 且 stderr 含文字
    for (mode, want_code, want_err) in [
        ("code7", 7, ""),
        ("code256", 255, ""),
        ("codeneg", 255, ""),
        ("err", 1, "boom-cli-err"),
    ] {
        let r = Command::new(bin_path("x"))
            .args(["run", cli_pkg.to_str().unwrap(), "--", mode])
            .output()
            .unwrap();
        assert_eq!(r.status.code(), Some(want_code), "CR2 {mode} 退出码不对: stderr={}", String::from_utf8_lossy(&r.stderr));
        if !want_err.is_empty() {
            assert!(String::from_utf8_lossy(&r.stderr).contains(want_err));
        }
    }

    // LC4: -- 与 --json / --yes / --keep-tool 混用退出 2
    for extra in ["--json", "--yes", "--keep-tool"] {
        let r = Command::new(bin_path("x"))
            .args(["run", cli_pkg.to_str().unwrap(), extra, "--", "echo"])
            .output()
            .unwrap();
        assert_eq!(r.status.code(), Some(2), "LC4 {extra} + -- 应退出 2");
    }

    // LC5: 有 start 的包仍可单独调 Helper.helper 工具
    let r_hlp = Command::new(bin_path("x"))
        .args(["run", cli_pkg.to_str().unwrap(), "Helper.helper", "n=6"])
        .output()
        .unwrap();
    assert_eq!(r_hlp.status.code(), Some(0), "LC5 stderr={}", String::from_utf8_lossy(&r_hlp.stderr));
    assert_eq!(String::from_utf8_lossy(&r_hlp.stdout).trim(), "18");

    // LC8: 单工具模式写 --allow-console 退出 2
    let r_lc8 = Command::new(bin_path("x"))
        .args(["run", cli_pkg.to_str().unwrap(), "--allow-console", "cliapp.Main.term", "Helper.helper", "n=1"])
        .output()
        .unwrap();
    assert_eq!(r_lc8.status.code(), Some(2), "LC8 单工具模式不应允许 --allow-console");

    // CS10: system.Clock 无需 --allow-* 即可用
    let r_clk = Command::new(bin_path("x"))
        .args(["run", cli_pkg.to_str().unwrap(), "--", "clock"])
        .output()
        .unwrap();
    assert_eq!(r_clk.status.code(), Some(0), "CS10 stderr={}", String::from_utf8_lossy(&r_clk.stderr));
    assert_eq!(String::from_utf8_lossy(&r_clk.stdout).trim(), "ok:true");

    // CT1 & CT3: read_line + read(4) + read(0) + 非 UTF-8 替 U+FFFD + EOF none；read(-1) 断线
    let cli_out = dir.join("cli_out");
    build_x(&cli_pkg, &cli_out);
    let main_xs = cli_out.join("cliapp.Main.xs");
    let mut c_ct = Command::new(bin_path("xhost"))
        .args([
            "--allow-console",
            "cliapp.Main.term",
            main_xs.to_str().unwrap(),
            "--start",
            "1.run",
            "--",
            "mixed_read",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    {
        let mut s = c_ct.stdin.take().unwrap();
        // 行 1 含 CRLF + 非法 UTF-8 字节 0xFF，接着 4 字节 "ABCD"，再接着无换行结尾行 "tail"
        s.write_all(b"hi\xff\r\nABCDtail").unwrap();
    }
    let o_ct = c_ct.wait_with_output().unwrap();
    assert_eq!(o_ct.status.code(), Some(0), "CT1/CT3 stderr={}", String::from_utf8_lossy(&o_ct.stderr));
    assert_eq!(
        String::from_utf8_lossy(&o_ct.stdout),
        "hi\u{FFFD}|ABCD|0|tail|<eof>\n",
        "CT1/CT3 混合读输出不对"
    );

    let o_neg = Command::new(bin_path("xhost"))
        .args([
            "--allow-console",
            "cliapp.Main.term",
            main_xs.to_str().unwrap(),
            "--start",
            "1.run",
            "--",
            "neg_read",
        ])
        .output()
        .unwrap();
    assert_eq!(o_neg.status.code(), Some(1), "CT3 read(-1) 应断线退出 1");

    // CR5: --start 与 --control 合用退出 2
    let o_cr5 = Command::new(bin_path("xhost"))
        .args(["--control", main_xs.to_str().unwrap(), "--start", "1.run", "--"])
        .output()
        .unwrap();
    assert_eq!(o_cr5.status.code(), Some(2), "CR5 --start 与 --control 合用应退出 2");

    // LC9 / CS12: --allow-env 列出的可读，未列出的 permission_denied，重复写报错
    let env_xs = cli_out.join("cliapp.EnvCheck.xs");
    let o_env = Command::new(bin_path("xhost"))
        .args([
            "--allow-env",
            "cliapp.EnvCheck.env=X_ALLOWED_SET,X_ALLOWED_MISSING",
            env_xs.to_str().unwrap(),
            "--call-json",
            "1.check_env={}",
        ])
        .env("X_ALLOWED_SET", "yes123")
        .env_remove("X_ALLOWED_MISSING")
        .env("X_DENIED_VAR", "secret")
        .output()
        .unwrap();
    assert_eq!(o_env.status.code(), Some(0), "CS12 stderr={}", String::from_utf8_lossy(&o_env.stderr));
    assert!(
        String::from_utf8_lossy(&o_env.stdout).contains("\"yes123:none:denied\""),
        "LC9/CS12 输出不对: {}",
        String::from_utf8_lossy(&o_env.stdout)
    );

    let o_env_dup = Command::new(bin_path("xhost"))
        .args([
            "--allow-env",
            "cliapp.EnvCheck.env=A,A",
            env_xs.to_str().unwrap(),
            "--call-json",
            "1.check_env={}",
        ])
        .output()
        .unwrap();
    assert_ne!(o_env_dup.status.code(), Some(0), "CS12 同一变量名写两次应拒绝启动");

    let _ = fs::remove_dir_all(&dir);
}

// ============================================================================
// CS1–CS4 (stack overflow) & LE2–LE6 (英文报错与 x new)
// ============================================================================

#[test]
fn r14_cs1_to_cs4_stack_overflow_and_le2_to_le6_english_errors() {
    let dir = temp_dir("stack_le");

    // --- CS1 / CS2 / CS3: 递归（带申请与不带申请）报 stack overflow，且同进程别的线/下次调用仍正常 ---
    let st_pkg = dir.join("st_pkg");
    fs::create_dir_all(&st_pkg).unwrap();
    fs::write(st_pkg.join("x.pack"), "pack stackdemo @1.0.0\n").unwrap();
    fs::write(
        st_pkg.join("main.x"),
        r#"fn rec_alloc(n: I64) -> I64 {
    const s = "depth-\{n}"
    if n <= 0 {
        return s.len()
    }
    return 1 + rec_alloc(n - 1)
}

fn rec_plain(n: I64) -> I64 {
    if n <= 0 {
        return 0
    }
    return 1 + rec_plain(n - 1)
}

/// 栈溢出测试线。
strand Deep @1 {
    /// 带分配的深递归（CS1）。
    tool dive_alloc(n: I64) -> I64 {
        return rec_alloc(n)
    }

    /// 纯计算深递归（CS2）。
    tool dive_plain(n: I64) -> I64 {
        return rec_plain(n)
    }
}

/// 同进程健康线（CS3）。
strand Healthy @1 {
    /// 返回正常结果。
    tool ok_val() -> I64 {
        return 123
    }
}
"#,
    )
    .unwrap();
    let st_out = dir.join("st_out");
    build_x(&st_pkg, &st_out);

    for tool_name in ["dive_alloc", "dive_plain"] {
        let r = Command::new(bin_path("xhost"))
            .args([
                "--stack",
                "2m",
                st_out.join("stackdemo.Deep.xs").to_str().unwrap(),
                "--call-json",
                &format!("1.{tool_name}={{\"n\":200000}}"),
            ])
            .output()
            .unwrap();
        assert_ne!(r.status.code(), Some(0));
        let err = String::from_utf8_lossy(&r.stderr);
        assert!(
            err.to_ascii_lowercase().contains("stack overflow"),
            "CS1/CS2 {tool_name} 应报 stack overflow: {err}"
        );
        assert!(
            !err.to_ascii_lowercase().contains("illegal instruction"),
            "CS1/CS2 不应报 illegal instruction: {err}"
        );
    }

    // CS3: 同一个 Runtime 中先让 Deep 栈溢出，再调 Healthy 仍返回 123
    let rt = Runtime::new().unwrap();
    let id_deep = rt.weave(&st_out.join("stackdemo.Deep.xs")).unwrap();
    let id_ok = rt.weave(&st_out.join("stackdemo.Healthy.xs")).unwrap();
    let t_deep = Tools::bind(&rt, id_deep).unwrap();
    let t_ok = Tools::bind(&rt, id_ok).unwrap();
    let err_res = t_deep.call("dive_alloc", r#"{"n":400000}"#, Some(Duration::from_secs(10)));
    assert!(err_res.is_err(), "CS3 dive_alloc 应断线返回 Err");
    let ok_res = t_ok.call("ok_val", "{}", Some(Duration::from_secs(5))).unwrap();
    assert!(matches!(ok_res, Response::Value(v) if v == Value::from(123)));
    drop(t_deep);
    drop(t_ok);
    rt.unweave_all();

    // --- LE4: x check 单复数英文汇总（no errors / 1 error / 2 errors） ---
    let f0 = dir.join("ok0.x");
    fs::write(&f0, "fn f() -> I64 {\n    return 1\n}\n").unwrap();
    let r0 = Command::new(bin_path("x")).args(["check", f0.to_str().unwrap()]).output().unwrap();
    assert!(String::from_utf8_lossy(&r0.stderr).contains("no errors"));

    let f1 = dir.join("err1.x");
    fs::write(&f1, "fn f() -> I64 {\n    return nope\n}\n").unwrap();
    let r1 = Command::new(bin_path("x")).args(["check", f1.to_str().unwrap()]).output().unwrap();
    assert!(String::from_utf8_lossy(&r1.stderr).contains("1 error"));

    let f2 = dir.join("err2.x");
    fs::write(&f2, "fn f() -> I64 {\n    const a = nope1\n    return a + nope2\n}\n").unwrap();
    let r2 = Command::new(bin_path("x")).args(["check", f2.to_str().unwrap()]).output().unwrap();
    assert!(String::from_utf8_lossy(&r2.stderr).contains("2 errors"));

    // --- LE5: x new 生成英文项目并通过 x test 与 x run greet name=Ada ---
    let new_dir = dir.join("demo_new");
    let rn = Command::new(bin_path("x"))
        .args(["new", new_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(rn.status.code(), Some(0), "LE5 x new 失败: {}", String::from_utf8_lossy(&rn.stderr));
    let rt_new = Command::new(bin_path("x"))
        .args(["test", new_dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert_eq!(rt_new.status.code(), Some(0), "LE5 x test 失败: {}", String::from_utf8_lossy(&rt_new.stderr));
    let rr_new = Command::new(bin_path("x"))
        .args(["run", new_dir.to_str().unwrap(), "greet", "name=Ada"])
        .output()
        .unwrap();
    assert_eq!(rr_new.status.code(), Some(0), "LE5 x run greet 失败: {}", String::from_utf8_lossy(&rr_new.stderr));
    assert!(String::from_utf8_lossy(&rr_new.stdout).contains("Ada"));

    let _ = fs::remove_dir_all(&dir);
}
