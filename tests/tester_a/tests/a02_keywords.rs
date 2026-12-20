//! A2 关键字完整覆盖测试：规范 2.4 节的全部保留字与上下文词。

const RESERVED_WORDS: &[&str] = &[
    "act", "after", "and", "apply", "as", "backward", "break", "choice", "commutes", "compensate",
    "const", "continue", "distinct", "do", "draft", "during", "else", "expect", "false", "fire",
    "fn", "for", "forward", "from", "give", "hold", "if", "in", "interface", "keep", "match", "membrane",
    "migrate", "need", "not", "optional", "or", "otherwise", "pay", "provide", "pub", "record",
    "require", "return", "reweave", "self", "set", "strand", "test", "together", "tool", "trial",
    "true", "undo", "unweave", "use", "uses", "var", "view", "wait", "weave", "while", "within",
];

const CONTEXT_WORDS: &[&str] = &[
    "field", "at", "read", "write", "layered", "shared", "len", "quiet", "none", "replace", "with",
    "retire", "insert", "limit",
];

#[test]
fn all_reserved_words_rejected_as_const_name() {
    let mut failures = Vec::new();
    for kw in RESERVED_WORDS {
        let src = format!("fn f() {{\n    const {kw} = 1\n}}\n");
        let parsed = x_syntax::parse_source(&src);
        let has_x0020 = parsed.diags.iter().any(|d| d.code == "X0020");
        if !has_x0020 {
            failures.push(format!("{kw}: got {:?}", parsed.diags));
        }
    }
    assert!(
        failures.is_empty(),
        "以下保留字未被作为 X0020 拒绝:\n{}",
        failures.join("\n")
    );
}

#[test]
fn all_context_words_allowed_as_const_name() {
    let mut failures = Vec::new();
    for kw in CONTEXT_WORDS {
        let src = format!("fn f() {{\n    const {kw} = 1\n}}\n");
        let parsed = x_syntax::parse_source(&src);
        if !parsed.diags.is_empty() {
            failures.push(format!("{kw}: got {:?}", parsed.diags));
        }
    }
    assert!(
        failures.is_empty(),
        "以下上下文词不能用作普通名字:\n{}",
        failures.join("\n")
    );
}
