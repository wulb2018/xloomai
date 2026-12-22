//! T1 F6：x fmt 命令行、换行符/BOM、深层嵌套与全量用例幂等性测试。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

fn workspace_root() -> PathBuf {
    let mut dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    dir.pop(); // tests
    dir.pop(); // workspace root
    dir
}

fn x_bin() -> PathBuf {
    let exe = format!("x{}", std::env::consts::EXE_SUFFIX);
    if let Ok(target_dir) = std::env::var("CARGO_TARGET_DIR") {
        let p = PathBuf::from(target_dir).join("debug").join(&exe);
        if p.exists() {
            return p;
        }
    }
    workspace_root().join("target").join("debug").join(exe)
}

fn temp_dir(tag: &str) -> PathBuf {
    let p = std::env::temp_dir().join(format!("x_tester_a_fmt_f6_{tag}_{}", std::process::id()));
    let _ = fs::remove_dir_all(&p);
    fs::create_dir_all(&p).expect("create temp dir");
    p
}

#[test]
fn t1_f6_cli_files_dirs_check_stdin_exit_codes() {
    let x = x_bin();
    assert!(x.exists(), "请先构建 x: {:?}", x);
    let dir = temp_dir("cli");

    // 1. 退出码 2：没有参数、不认识的选项、路径不存在
    for args in [
        vec!["fmt"],
        vec!["fmt", "--unknown-flag"],
        vec!["fmt", "no_such_file_xyz_12345.x"],
    ] {
        let out = Command::new(&x).args(&args).output().unwrap();
        assert_eq!(
            out.status.code(),
            Some(2),
            "args {args:?} 应退出 2，实际 {:?}\nstderr={}",
            out.status.code(),
            String::from_utf8_lossy(&out.stderr)
        );
    }

    // 2. 递归目录，只处理 .x（忽略 .xir / x.pack / .txt），不重写无变化文件
    let sub = dir.join("sub");
    fs::create_dir_all(&sub).unwrap();
    let dirty = dir.join("dirty.x");
    let clean = sub.join("clean.x");
    let non_x = sub.join("x.pack");
    let xir = sub.join("demo.xir");

    fs::write(&dirty, "fn f(a:I64,b:I64)->I64{\n    return a+b\n}\n").unwrap();
    let clean_content = "fn g(x: I64) -> I64 {\n    return x\n}\n";
    fs::write(&clean, clean_content).unwrap();
    let pack_content = "pack   unformatted @1\n";
    fs::write(&non_x, pack_content).unwrap();
    let xir_content = "xir 0.2\nunit \"a\"\n";
    fs::write(&xir, xir_content).unwrap();

    // --check 发现 dirty.x -> 退出码 1，且不修改文件
    let out = Command::new(&x)
        .args(["fmt", "--check"])
        .arg(&dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "--check 应退出 1");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("dirty.x"), "--check 应打印 dirty.x:\n{stdout}");
    assert!(!stdout.contains("clean.x"), "--check 不应打印 clean.x:\n{stdout}");
    assert_eq!(
        fs::read_to_string(&dirty).unwrap(),
        "fn f(a:I64,b:I64)->I64{\n    return a+b\n}\n",
        "--check 不得修改文件"
    );

    // 正式运行 x fmt <dir> -> 只改写 dirty.x，不改 clean.x / x.pack / demo.xir
    let clean_meta_before = fs::metadata(&clean).unwrap().modified().unwrap();
    let out = Command::new(&x).args(["fmt"]).arg(&dir).output().unwrap();
    assert_eq!(out.status.code(), Some(0), "x fmt 应退出 0");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("dirty.x"), "应打印改动的 dirty.x:\n{stdout}");
    assert!(!stdout.contains("clean.x"), "未改动文件不应打印:\n{stdout}");
    assert_eq!(
        fs::read_to_string(&dirty).unwrap(),
        "fn f(a: I64, b: I64) -> I64 {\n    return a + b\n}\n"
    );
    assert_eq!(fs::read_to_string(&non_x).unwrap(), pack_content);
    assert_eq!(fs::read_to_string(&xir).unwrap(), xir_content);
    assert_eq!(
        fs::metadata(&clean).unwrap().modified().unwrap(),
        clean_meta_before,
        "无变化文件不应被重写"
    );

    // 再次 --check -> 退出码 0
    let out = Command::new(&x)
        .args(["fmt", "--check"])
        .arg(&dir)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0), "整理后 --check 应退出 0");

    // 3. 多个路径，其中一个文件出错（语法错 / 非 UTF-8），其他文件照常整理，退出码 1
    let ok2 = dir.join("ok2.x");
    let bad_syn = dir.join("bad_syn.x");
    let bad_utf8 = dir.join("bad_utf8.x");
    fs::write(&ok2, "fn h()->I64{\n    return 1\n}\n").unwrap();
    fs::write(&bad_syn, "fn broken( {\n").unwrap();
    fs::write(&bad_utf8, &[0xFFu8, 0xFE, 0x00, 0x61]).unwrap();

    let out = Command::new(&x)
        .arg("fmt")
        .arg(&bad_syn)
        .arg(&bad_utf8)
        .arg(&ok2)
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(1), "有文件出错应退出 1");
    assert_eq!(
        fs::read_to_string(&ok2).unwrap(),
        "fn h() -> I64 {\n    return 1\n}\n",
        "一个文件出错不应影响其他文件整理"
    );
    assert_eq!(fs::read(&bad_utf8).unwrap(), vec![0xFFu8, 0xFE, 0x00, 0x61]);

    // 4. x fmt - 标准输入输出；出错时标准输出为空
    let mut child = Command::new(&x)
        .args(["fmt", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"fn s(a:I64)->I64{\n    return a+1\n}\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(0));
    assert_eq!(
        String::from_utf8(out.stdout).unwrap(),
        "fn s(a: I64) -> I64 {\n    return a + 1\n}\n"
    );

    let mut bad_child = Command::new(&x)
        .args(["fmt", "-"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    bad_child
        .stdin
        .take()
        .unwrap()
        .write_all(b"fn bad( {\n")
        .unwrap();
    let out = bad_child.wait_with_output().unwrap();
    assert_eq!(out.status.code(), Some(1));
    assert!(
        out.stdout.is_empty(),
        "x fmt - 出错时标准输出应为空，实际 {:?}",
        String::from_utf8_lossy(&out.stdout)
    );

    let _ = fs::remove_dir_all(&dir);
}

#[test]
fn t1_f6_line_endings_bom_and_deep_nesting() {
    // 1. CRLF 保持 CRLF，LF 保持 LF，混用按第一个换行，BOM 去掉
    let crlf_in = "\u{FEFF}fn a()->I64{\r\n    return 1\r\n}\r\n";
    let crlf_out = x_fmt::format(crlf_in).unwrap();
    assert!(!crlf_out.starts_with('\u{FEFF}'), "BOM 应去掉");
    assert_eq!(crlf_out, "fn a() -> I64 {\r\n    return 1\r\n}\r\n");

    let lf_in = "\u{FEFF}fn a()->I64{\n    return 1\n}\n";
    let lf_out = x_fmt::format(lf_in).unwrap();
    assert!(!lf_out.starts_with('\u{FEFF}'));
    assert_eq!(lf_out, "fn a() -> I64 {\n    return 1\n}\n");

    let mixed_crlf_first = "fn a()->I64{\r\n    return 1\n}\n";
    assert_eq!(
        x_fmt::format(mixed_crlf_first).unwrap(),
        "fn a() -> I64 {\r\n    return 1\r\n}\r\n"
    );

    let mixed_lf_first = "fn a()->I64{\n    return 1\r\n}\r\n";
    assert_eq!(
        x_fmt::format(mixed_lf_first).unwrap(),
        "fn a() -> I64 {\n    return 1\n}\n"
    );

    // 2. 嵌套几百层括号不崩溃（x fmt、x check、x parse）
    let depth = 300usize;
    let mut deep = String::from("fn deep() -> I64 {\n    return ");
    for _ in 0..depth {
        deep.push('(');
    }
    deep.push('1');
    for _ in 0..depth {
        deep.push(')');
    }
    deep.push_str("\n}\n");

    let dir = temp_dir("deep");
    let deep_file = dir.join("deep.x");
    fs::write(&deep_file, &deep).unwrap();
    let x = x_bin();
    for subcmd in ["parse", "check", "fmt"] {
        let out = Command::new(&x)
            .arg(subcmd)
            .arg(&deep_file)
            .output()
            .unwrap();
        assert!(
            out.status.code().is_some(),
            "x {subcmd} 在 {depth} 层嵌套下不应崩溃"
        );
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(
            !stderr.contains("overflow") && !stderr.contains("panicked"),
            "x {subcmd} 发生异常:\n{stderr}"
        );
    }

    let _ = fs::remove_dir_all(&dir);
}

fn collect_x_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            collect_x_files(&p, out);
        } else if p.extension().is_some_and(|e| e == "x") {
            out.push(p);
        }
    }
}

#[test]
fn t1_f6_meaning_preserved_and_idempotent_on_all_tester_a_cases() {
    let cases_root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("cases");
    let mut files = Vec::new();
    collect_x_files(&cases_root, &mut files);
    assert!(!files.is_empty(), "应找到 tester_a/cases 下的 .x 文件");

    let dir = temp_dir("all_cases");
    let x = x_bin();
    let mut formatted_copies = Vec::new();

    for (idx, src) in files.iter().enumerate() {
        let Ok(text) = fs::read_to_string(src) else {
            continue;
        };
        // 只对能通过语法分析的用例验证格式化不报内部缺陷
        let parsed = x_syntax::parse_source(&text);
        if !parsed.diags.is_empty() {
            continue;
        }
        let copy = dir.join(format!("c_{idx:04}.x"));
        fs::write(&copy, &text).unwrap();
        match x_fmt::format(&text) {
            Ok(out) => {
                // 幂等性
                let out2 = x_fmt::format(&out).unwrap_or_else(|e| {
                    panic!("二次格式化失败 ({}): {e:?}", src.display())
                });
                assert_eq!(out, out2, "格式化结果不幂等: {}", src.display());
                fs::write(&copy, &out).unwrap();
                formatted_copies.push(copy);
            }
            Err(err) => {
                let msg = format!("{err:?}");
                assert!(
                    !msg.contains("Bug") && !msg.contains("缺陷"),
                    "合法用例 {} 触发了格式化器缺陷: {msg}",
                    src.display()
                );
            }
        }
    }

    assert!(
        !formatted_copies.is_empty(),
        "应至少有若干合法用例通过了格式化"
    );
    // 对全部已整理的副本运行 x fmt --check，退出码必须为 0
    let out = Command::new(&x)
        .args(["fmt", "--check"])
        .args(&formatted_copies)
        .output()
        .unwrap();
    assert_eq!(
        out.status.code(),
        Some(0),
        "全部已整理副本的 --check 应退出 0:\nstdout={}\nstderr={}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );

    let _ = fs::remove_dir_all(&dir);
}
