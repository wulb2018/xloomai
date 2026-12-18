//! X 语言前端：词法分析、布局检查、语法分析，产出 AST 与前端诊断。
//!
//! 规范见仓库的 `spec/grammar.md` 与 `spec/diagnostics.md`。

pub mod ast;
pub mod diag;
mod expr;
pub mod layout;
pub mod lexer;
pub mod parser;
pub mod token;

pub use diag::{Diag, Fix};

/// 一个源文件的前端分析结果。
pub struct Parsed {
    /// 有词法错误或布局错误时为 `None`：这两类错误之后不再做语法分析。
    pub file: Option<ast::File>,
    /// 按位置排序的诊断。
    pub diags: Vec<Diag>,
}

/// 对一个源文件做完整的前端分析。
pub fn parse_source(src: &str) -> Parsed {
    let src = src.strip_prefix('\u{feff}').unwrap_or(src);
    let lexed = lexer::lex(src);
    if !lexed.diags.is_empty() {
        return Parsed { file: None, diags: sorted(lexed.diags) };
    }
    if let Some(d) = layout::check(&lexed.tokens) {
        return Parsed { file: None, diags: vec![d] };
    }
    let (file, diags) = parser::parse(lexed.tokens);
    Parsed { file: Some(file), diags: sorted(diags) }
}

fn sorted(mut d: Vec<Diag>) -> Vec<Diag> {
    d.sort_by_key(|x| (x.line, x.col));
    d
}
