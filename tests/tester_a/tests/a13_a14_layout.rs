//! A13 少了 `}` 的定位 + A14 括号配对与错误截断。

#[test]
fn a13_missing_brace_in_if_mentions_opening_line() {
    let src = "\
fn f(x: Bool) {
    if x {
        log(\"a\")
    log(\"after\")
}
";
    let parsed = x_syntax::parse_source(src);
    assert_eq!(parsed.diags.len(), 1, "期望只报 1 条诊断: {:?}", parsed.diags);
    let d = &parsed.diags[0];
    assert_eq!(d.code, "X0012");
    assert_eq!(d.line, 4);
    assert!(
        d.message.contains("2"),
        "X0012 说明应指出第 2 行打开的块，实际: {}",
        d.message
    );
}

#[test]
fn a13_missing_brace_in_for_mentions_opening_line() {
    let src = "\
fn f() {
    for i in 0..5 {
        log(\"x\")
}
fn g() {
}
";
    let parsed = x_syntax::parse_source(src);
    assert_eq!(parsed.diags.len(), 1, "期望只报 1 条诊断: {:?}", parsed.diags);
    let d = &parsed.diags[0];
    assert_eq!(d.code, "X0012");
    assert_eq!(d.line, 4);
    assert!(
        d.message.contains("2"),
        "X0012 说明应指出第 2 行打开的 for 块，实际: {}",
        d.message
    );
}

#[test]
fn a13_missing_brace_in_match_mentions_opening_line() {
    let src = "\
fn f(x: I64) {
    match x {
        1 => log(\"one\")
    log(\"after\")
}
";
    let parsed = x_syntax::parse_source(src);
    assert_eq!(parsed.diags.len(), 1, "期望只报 1 条诊断: {:?}", parsed.diags);
    let d = &parsed.diags[0];
    assert_eq!(d.code, "X0012");
    assert_eq!(d.line, 4);
    assert!(
        d.message.contains("2"),
        "X0012 说明应指出第 2 行打开的 match 块，实际: {}",
        d.message
    );
}

#[test]
fn a13_missing_brace_in_record_lit_mentions_opening_line() {
    let src = "\
fn f() {
    const p = Point {
        x: 1,
        y: 2,
    log(\"after\")
}
";
    let parsed = x_syntax::parse_source(src);
    assert_eq!(parsed.diags.len(), 1, "期望只报 1 条诊断: {:?}", parsed.diags);
    let d = &parsed.diags[0];
    assert_eq!(d.code, "X0012");
    assert_eq!(d.line, 5);
    assert!(
        d.message.contains("2"),
        "X0012 说明应指出第 2 行打开的记录字面量，实际: {}",
        d.message
    );
}

#[test]
fn a13_missing_brace_at_eof_mentions_opening_line() {
    let src = "\
fn f() {
    if true {
        const a = 1
    }
";
    let parsed = x_syntax::parse_source(src);
    assert_eq!(parsed.diags.len(), 1, "期望只报 1 条诊断: {:?}", parsed.diags);
    let d = &parsed.diags[0];
    assert_eq!(d.code, "X0014");
    assert!(
        d.line == 1 || d.message.contains("1"),
        "X0014 应指出第 1 行打开的块，实际 line={} msg={}",
        d.line,
        d.message
    );
}

#[test]
fn a14_multiple_layout_errors_only_first() {
    let src = "\
fn f() {
  const a = 1
      const b = 2
}
";
    let parsed = x_syntax::parse_source(src);
    assert!(parsed.file.is_none());
    assert_eq!(parsed.diags.len(), 1, "多处布局错误应只报第一个: {:?}", parsed.diags);
    assert_eq!(parsed.diags[0].code, "X0012");
    assert_eq!(parsed.diags[0].line, 2);
}

#[test]
fn a14_lex_error_suppresses_syntax() {
    let src = "\
fn f() {
    const a = $1
    const match = 2
}
";
    let parsed = x_syntax::parse_source(src);
    assert!(parsed.file.is_none(), "有词法错误时不应做语法分析");
    assert!(parsed.diags.iter().all(|d| d.code == "X0001"), "不应出现语法错误: {:?}", parsed.diags);
}

#[test]
fn a14_layout_error_suppresses_syntax() {
    let src = "\
fn f() {
  const a = 1
    const match = 2
}
";
    let parsed = x_syntax::parse_source(src);
    assert!(parsed.file.is_none(), "有布局错误时不应做语法分析");
    assert_eq!(parsed.diags.len(), 1);
    assert_eq!(parsed.diags[0].code, "X0012");
}
