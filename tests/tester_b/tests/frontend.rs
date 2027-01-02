//! 用例跑不到的部分：诊断条数、可套用的改法、语法树，以及 `x parse` / `x cases`。

use std::path::PathBuf;
use std::process::Command;

use x_syntax::ast::{ExprKind, ItemKind, StmtKind};
use x_syntax::parse_file;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read_case(rel: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(rel);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("读取 {}：{e}", path.display()))
}

fn x_bin() -> PathBuf {
    let root = repo();
    let bin = root.join(if cfg!(windows) { "target/debug/x.exe" } else { "target/debug/x" });
    if !bin.exists() {
        let status = Command::new("cargo")
            .args(["build", "-p", "x"])
            .current_dir(&root)
            .status()
            .expect("启动 cargo 失败");
        assert!(status.success(), "构建命令行 x 失败");
    }
    bin
}

fn run_x(args: &[&str]) -> std::process::Output {
    let bin = x_bin();
    Command::new(&bin)
        .args(args)
        .current_dir(repo())
        .output()
        .unwrap_or_else(|e| panic!("运行 {}：{e}", bin.display()))
}

#[test]
fn one_line_block_reports_exactly_one_error() {
    let src = read_case("cases/m1/b18-recover/003-one-line-block.x");
    let parsed = parse_file("003-one-line-block.x", &src);
    assert_eq!(parsed.diags.len(), 1, "{:?}", parsed.diags);
    assert_eq!(parsed.diags[0].code, "X0020");
}

#[test]
fn three_unrelated_errors_are_all_reported() {
    let src = read_case("cases/m1/b18-recover/001-three-sites.x");
    let parsed = parse_file("001-three-sites.x", &src);
    let codes: Vec<_> = parsed.diags.iter().map(|d| d.code).collect();
    assert_eq!(codes, ["X0102", "X0404", "X0410"], "{:?}", parsed.diags);
}

#[test]
fn pay_budget_does_not_swallow_the_next_named_arg() {
    let src = read_case("cases/m1/b15-args/009-pay-not-swallowed.x");
    let parsed = parse_file("009-pay-not-swallowed.x", &src);
    assert!(parsed.diags.is_empty(), "{:?}", parsed.diags);
    let file = parsed.file.expect("应该有语法树");
    let ItemKind::Fn(func) = &file.items[0].kind else { panic!("顶层应该是函数") };
    let StmtKind::Expr { expr, undo: None } = &func.body.stmts[0].kind else { panic!("应该是表达式语句") };
    let ExprKind::Call { args, .. } = &expr.kind else { panic!("应该是调用") };
    assert_eq!(args.len(), 2, "具名参数 b 不应该被算进 pay 的预算");
    assert_eq!(args[0].name.as_ref().map(|n| n.name.as_str()), Some("a"));
    assert_eq!(args[1].name.as_ref().map(|n| n.name.as_str()), Some("b"));
    let ExprKind::Pay { within, .. } = &args[0].value.kind else { panic!("参数 a 的值应该是 pay") };
    assert_eq!(within.len(), 2);
    assert!(matches!(&within[0].kind, ExprKind::Qty { unit, .. } if unit == "s"));
    assert!(matches!(&within[1].kind, ExprKind::Qty { unit, .. } if unit == "tok"));
}

#[test]
fn json_fix_renames_and_inserts_set() {
    let out = run_x(&[
        "check",
        "--json",
        "tests/tester_b/cases/m1/b02-name/004-fn-camel.x",
        "tests/tester_b/cases/m1/b02-name/003-record-underscore.x",
        "tests/tester_b/cases/m1/b09-assign/002-missing-set.x",
    ]);
    assert_eq!(out.status.code(), Some(1), "{}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8(out.stdout).expect("json 应该是 UTF-8");
    assert!(
        text.contains(r#""code":"X0103""#) && text.contains(r#""replace":"bad_name""#) && text.contains(r#""len":7"#),
        "函数名的改法不对：{text}"
    );
    assert!(
        text.contains(r#""code":"X0101""#) && text.contains(r#""replace":"FooBar""#),
        "类型名的改法不对：{text}"
    );
    assert!(
        text.contains(r#""code":"X0102""#) && text.contains(r#""len":0,"replace":"set ""#),
        "漏写 set 的改法不对：{text}"
    );
}

#[test]
fn parse_prints_the_syntax_tree() {
    let out = run_x(&["parse", "tests/tester_b/meta/parse-target.x"]);
    assert_eq!(out.status.code(), Some(0), "{}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8(out.stdout).expect("语法树应该是 UTF-8");
    assert!(text.contains("File {"), "应该打印语法树：{text}");
    assert!(text.contains("parse_me"), "语法树里应该有函数名：{text}");
}

#[test]
fn cases_rejects_bad_headers() {
    let samples = [
        ("tests/tester_b/meta/no-case.x", "`// case: description` is missing"),
        ("tests/tester_b/meta/bad-code.x", "the error code in"),
        ("tests/tester_b/meta/ok-and-error.x", "`expect: ok` and `expect: error` cannot be used together"),
        ("tests/tester_b/meta/no-expect.x", "`// expect: ...` is missing"),
    ];
    for (path, reason) in samples {
        let out = run_x(&["cases", path]);
        assert_eq!(out.status.code(), Some(1), "{path}");
        let text = String::from_utf8(out.stdout).expect("输出应该是 UTF-8");
        assert!(text.contains("FAIL"), "{path}: {text}");
        assert!(text.contains("the case header is malformed"), "{path}: {text}");
        assert!(text.contains(reason), "{path} 应该说明 {reason}，实际：{text}");
    }
}
