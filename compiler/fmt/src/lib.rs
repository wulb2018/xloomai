//! X 源码的格式化器（`x fmt`）。规则见 spec/format.md。
//!
//! 只改空白、换行、末尾逗号和空行。返回之前重新分析一遍结果，和原来的语法树、注释逐一比较，
//! 有任何不同都当作格式化器自己的缺陷报告，不交出结果。

mod print;
mod tree;

pub use print::WIDTH;

use x_syntax::ast::File;
use x_syntax::lexer::{lex, Lexed};
use x_syntax::token::{Kw, Tok, Token, P};
use x_syntax::{layout, parser, Diag};

#[derive(Debug)]
pub enum Error {
    /// 源码有词法、布局或语法错误，整理不了。
    Source(Vec<Diag>),
    /// 格式化器自己的缺陷：结果和原来的程序不一致。
    Internal(String),
}

/// 整理一个 `.x` 源文件，返回整理后的全文。
pub fn format(src: &str) -> Result<String, Error> {
    let body = src.strip_prefix('\u{feff}').unwrap_or(src);
    let lexed = lex(body);
    let (_, before) = parse(&lexed)?;
    let comments = lexed.comments.clone();
    let tokens = lexed.tokens.clone();
    let chars: Vec<char> = body.chars().collect();
    let source = tree::Source::new(lexed, &chars);
    let file = source.file().ok_or_else(|| Error::Internal("cannot make sense of the brackets".into()))?;
    let mut out = print::block(&source, &file, 0);
    if !out.is_empty() {
        out.push('\n');
    }

    let again = lex(&out);
    if let Some(d) = again.diags.first().cloned().or_else(|| layout::check(&again.tokens)) {
        return Err(Error::Internal(format!("line {} of the formatted text has {}: {}", d.line, d.code, d.message)));
    }
    if !again.comments.iter().map(|c| &c.text).eq(comments.iter().map(|c| &c.text)) {
        return Err(Error::Internal("the comments of the formatted text differ from the original".into()));
    }
    if !same_tokens(&tokens, &again.tokens) {
        return Err(Error::Internal("the tokens of the formatted text differ from the original".into()));
    }
    match parse(&again) {
        Ok((_, after)) if after == before => {}
        _ => return Err(Error::Internal("the syntax tree of the formatted text differs from the original".into())),
    }

    let crlf = body.find('\n').is_some_and(|i| body[..i].ends_with('\r'));
    Ok(if crlf { out.replace('\n', "\r\n") } else { out })
}

/// 语法分析。返回语法树，以及去掉位置以后的文字形式，用来比较两次分析的结果。
fn parse(lexed: &Lexed) -> Result<(File, String), Error> {
    if lexed.diags.iter().any(|d| d.code != "X0010") {
        return Err(Error::Source(lexed.diags.clone()));
    }
    if let Some(d) = layout::check(&lexed.tokens) {
        if d.code != "X0012" || !indent_consistent(&lexed.tokens) {
            return Err(Error::Source(vec![d]));
        }
    }
    let mut tokens = lexed.tokens.clone();
    for t in &mut tokens {
        if let Tok::Doc(s) = &mut t.tok {
            s.truncate(s.trim_end().len());
        }
    }
    // `test` 块写在哪个文件里不影响排版，一律按测试文件分析。
    let (file, diags) = parser::parse(tokens, true);
    let mut bad: Vec<Diag> = diags.into_iter().filter(|d| d.code < "X0100").collect();
    if !bad.is_empty() {
        bad.sort_by_key(|d| (d.line, d.col));
        return Err(Error::Source(bad));
    }
    let text = without_pos(&format!("{file:?}"));
    Ok((file, text))
}

/// 从语法树的文字形式里去掉所有位置（`Pos { line: 1, col: 2 }`）。
fn without_pos(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find("Pos { line: ") {
        out.push_str(&rest[..i]);
        rest = match rest[i..].find('}') {
            Some(j) => &rest[i + j + 1..],
            None => "",
        };
    }
    out.push_str(rest);
    out
}

/// 除了换行和末尾逗号，两串词法单元是不是一样。字符串只比较插值以外的部分，插值由语法树比较。
fn same_tokens(a: &[Token], b: &[Token]) -> bool {
    use x_syntax::token::StrPart;
    fn key(ts: &[Token]) -> Vec<Tok> {
        let ts: Vec<&Token> = ts.iter().filter(|t| t.tok != Tok::NL).collect();
        let mut out = Vec::with_capacity(ts.len());
        for (i, t) in ts.iter().enumerate() {
            let closing = ts.get(i + 1).is_some_and(|n| matches!(n.tok, Tok::P(P::RParen | P::RBracket | P::RBrace)));
            match &t.tok {
                Tok::P(P::Comma) if closing => {}
                Tok::Doc(s) => out.push(Tok::Doc(s.trim_end().to_string())),
                Tok::Str(parts) => out.push(Tok::Str(
                    parts
                        .iter()
                        .map(|p| match p {
                            StrPart::Interp { .. } => StrPart::Interp { src: String::new(), line: 0, col: 0 },
                            lit => lit.clone(),
                        })
                        .collect(),
                )),
                t => out.push(t.clone()),
            }
        }
        out
    }
    key(a) == key(b)
}

/// 缩进是不是自成一套、和大括号说的是同一件事，只是宽度不对（spec/format.md 第 6 节）。
fn indent_consistent(tokens: &[Token]) -> bool {
    struct Open {
        brace: bool,
        /// 开括号所在行的缩进。
        outer: u32,
        /// 块里各行的缩进，读到第一行时定下。
        inner: Option<u32>,
    }
    let mut stack: Vec<Open> = Vec::new();
    let mut top: Option<u32> = None;
    let mut line = 0;
    for t in tokens {
        let continued = matches!(t.tok, Tok::Kw(Kw::Compensate | Kw::After) | Tok::MStr(_));
        if t.first_on_line && !matches!(t.tok, Tok::NL | Tok::Eof) && !continued {
            let ok = match stack.last_mut() {
                Some(o) if !o.brace => true,
                Some(o) if t.tok == Tok::P(P::RBrace) => t.indent == o.outer,
                Some(o) => t.indent > o.outer && *o.inner.get_or_insert(t.indent) == t.indent,
                None => *top.get_or_insert(t.indent) == t.indent,
            };
            if !ok {
                return false;
            }
            line = t.indent;
        }
        match t.tok {
            Tok::P(P::LBrace) => stack.push(Open { brace: true, outer: line, inner: None }),
            Tok::P(P::LParen | P::LBracket) => stack.push(Open { brace: false, outer: line, inner: None }),
            Tok::P(P::RBrace) if !stack.pop().is_some_and(|o| o.brace) => return false,
            Tok::P(P::RParen | P::RBracket) if stack.pop().is_none_or(|o| o.brace) => return false,
            _ => {}
        }
    }
    stack.is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fmt(src: &str) -> String {
        match format(src) {
            Ok(s) => s,
            Err(e) => panic!("{e:?}"),
        }
    }

    /// 标准库和规范示例都已经整理过：格式化器一改，这里最先看出影响。
    #[test]
    fn own_sources_are_formatted() {
        fn walk(dir: &std::path::Path, n: &mut usize) {
            for e in std::fs::read_dir(dir).unwrap() {
                let p = e.unwrap().path();
                if p.is_dir() {
                    walk(&p, n);
                } else if p.extension().is_some_and(|e| e == "x") {
                    let src = std::fs::read_to_string(&p).unwrap();
                    assert!(fmt(&src) == src, "{} 没有整理过，运行 x fmt", p.display());
                    *n += 1;
                }
            }
        }
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let mut n = 0;
        walk(&root.join("std/x"), &mut n);
        walk(&root.join("spec/examples"), &mut n);
        assert!(n > 15);
    }

    /// 折开参数表时，lambda 参数之间和 `within` 预算里的逗号不隔开各项。
    #[test]
    fn labelled_for_with_step() {
        let src = "fn f(xs:List[I64]){\n    outer :for i,x in xs{\n        for _ in (0..i).reversed() step 2{\n            continue outer\n        }\n    }\n}\n";
        let out = fmt(src);
        assert!(out.contains("outer: for i, x in xs {\n        for _ in (0..i).reversed() step 2 {\n            continue outer\n"));
        assert_eq!(fmt(&out), out);
    }

    #[test]
    fn inner_commas_do_not_split_items() {
        let src = "fn f() {\n    g(\n        f: |a, b| a + b,\n        c: pay h() within 1s, 5tok,\n    )\n}\n";
        assert_eq!(fmt(src), src);
    }

    /// `during` 后面的名字写成大写也只是名字不对（X0103），后面的 `{` 是块，不是记录字面量。
    #[test]
    fn during_with_a_type_like_name() {
        let src = "strand S @1 {\n    during Clock {\n        ()\n    }\n}\n";
        assert_eq!(fmt(src), src);
    }

    #[test]
    fn migrate_with_a_type_like_name() {
        let src = "strand S @1 {\n    migrate n from I64 as Old {\n        ()\n    }\n}\n";
        assert_eq!(fmt(src), src);
    }

    /// 换行坏成了 `\r\r\n` 的文件：多出来的回车不算字符串的内容。
    #[test]
    fn doubled_carriage_returns() {
        let src = "fn f() {\r\r\n    const s =\r\r\n        \\\\a\r\r\n    g(s)\r\r\n}\r\r\n";
        assert_eq!(fmt(src), src.replace("\r\r", "\r"));
    }

    /// 下标写了好几个是错的（X0331），但整理两遍要一样。
    #[test]
    fn many_subscripts_settle_at_once() {
        let long = "s.int(lo: 1, hi: 6), ".repeat(5);
        let once = fmt(&format!("fn f() {{\n    b[{long}7, 8]\n}}\n"));
        assert_eq!(fmt(&once), once);
    }

    /// 圆括号里只有一项，没有能换行的运算符：自己不折（format.md 第 98 行），里面折开两处也一样。
    #[test]
    fn single_item_parens_never_break() {
        let long = "word_word_word_word: 1, ".repeat(5);
        let once = fmt(&format!("fn f() {{\n    const x = (aaaa.bbbb({long}z: 2).cccc({long}z: 2))\n}}\n"));
        assert!(once.contains("const x = (aaaa.bbbb(\n"), "{once}");
        assert!(once.contains("    ).cccc(\n"), "{once}");
        assert_eq!(fmt(&once), once);
    }

    /// 取字段后面的 `{` 是块；只有 `名字.名字 {` 才是记录字面量，和语法分析一致。
    #[test]
    fn field_of_a_value_is_not_a_record() {
        for cond in ["0.D", "g().D", "a[0].b.D", "self.D"] {
            let src = format!("fn f() {{\n    if {cond} {{\n        0\n    }}\n}}\n");
            assert_eq!(fmt(&src), src);
        }
        assert_eq!(fmt("fn f() {\n    const x = m.D {a: 1}\n}\n"), "fn f() {\n    const x = m.D { a: 1 }\n}\n");
    }

    /// 签名里的 `uses reweave` 是效应，不是 `reweave` 块的开头。
    #[test]
    fn uses_reweave_is_not_a_block() {
        assert_eq!(fmt("fn f() uses pay, reweave {\n}\n"), "fn f() uses pay, reweave {}\n");
        let src = "fn f() -> R uses reweave {\n    return reweave {\n        replace self with p\n    }\n}\n";
        assert_eq!(fmt(src), src);
    }

    /// 缩进宽度不对但自成一套，照大括号重排；和大括号矛盾就拒绝。
    #[test]
    fn indentation() {
        let want = "fn f() {\n    if a {\n        g()\n    }\n}\n";
        assert_eq!(fmt("fn f() {\n  if a {\n    g()\n  }\n}\n"), want);
        assert_eq!(fmt("fn f() {\n\tif a {\n\t\tg()\n\t}\n}\n"), want);
        match format("fn f() {\n    if a {\n        g()\n    h()\n    }\n}\n") {
            Err(Error::Source(d)) => assert_eq!((d[0].code, d[0].line), ("X0012", 4)),
            _ => panic!("应该报 X0012"),
        }
    }
}
