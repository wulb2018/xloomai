//! X 语言前端：词法分析、布局检查、语法分析，产出 AST 与前端诊断。
//!
//! 规范见仓库的 `spec/grammar.md` 与 `spec/diagnostics.md`。

pub mod ast;
pub mod diag;
mod expr;
pub mod habits;
pub mod layout;
pub mod lexer;
pub mod parser;
pub mod token;

pub use diag::{Diag, Fix};
pub use expr::within_ends;

/// 一个源文件的前端分析结果。
pub struct Parsed {
    /// 有词法错误或布局错误时为 `None`：这两类错误之后不再做语法分析。
    pub file: Option<ast::File>,
    /// 按位置排序的诊断。
    pub diags: Vec<Diag>,
}

/// 数目和单位：`1 error`、`2 errors`。
pub fn many(n: usize, what: &str) -> String {
    format!("{n} {what}{}", if n == 1 { "" } else { "s" })
}

/// 文件名以 `_test.x` 结尾的是测试文件，只有测试文件里能写 `test` 块。
pub fn is_test_file(name: &str) -> bool {
    name.ends_with("_test.x")
}

/// 按文件名决定是否当作测试文件，再做完整的前端分析。
pub fn parse_file(name: &str, src: &str) -> Parsed {
    parse_source_as(src, is_test_file(name))
}

/// 把源码当作普通文件（不是测试文件）做完整的前端分析。
pub fn parse_source(src: &str) -> Parsed {
    parse_source_as(src, false)
}

/// 对一个源文件做完整的前端分析。`test_file` 表示它是不是测试文件。
pub fn parse_source_as(src: &str, test_file: bool) -> Parsed {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let lexed = lexer::lex(src);
    if !lexed.diags.is_empty() {
        return Parsed { file: None, diags: sorted(lexed.diags) };
    }
    if let Some(d) = layout::check(&lexed.tokens) {
        return Parsed { file: None, diags: vec![d] };
    }
    let (file, diags) = parser::parse(lexed.tokens, test_file);
    Parsed { file: Some(file), diags: sorted(diags) }
}

fn sorted(mut d: Vec<Diag>) -> Vec<Diag> {
    d.sort_by_key(|x| (x.line, x.col));
    d
}
