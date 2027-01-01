//! 布局规则：缩进必须与大括号一致（spec/grammar.md 第 4 节）。
//!
//! 一个缩进错误往往让后面所有行都跟着错，所以只报告第一个。

use crate::diag::Diag;
use crate::token::{Kw, Tok, Token, P};

struct Open {
    kind: P,
    line: u32,
    col: u32,
}

pub fn check(tokens: &[Token]) -> Option<Diag> {
    let mut stack: Vec<Open> = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        if t.first_on_line && !matches!(t.tok, Tok::NL | Tok::Eof) {
            let d = stack.iter().filter(|o| o.kind == P::LBrace).count() as u32;
            let in_paren = stack.iter().any(|o| o.kind != P::LBrace);
            let cont = matches!(t.tok, Tok::Kw(Kw::Compensate | Kw::After) | Tok::MStr(_));
            let closing = t.tok == Tok::P(P::RBrace);
            let base = 4 * d;
            let ok = |indent: u32| {
                if closing {
                    // `}` 和它的 `{` 写在圆括号或方括号里时，外面的括号可能已经多缩进了几层。
                    d == 0 || if in_paren { indent >= base - 4 } else { indent == base - 4 }
                } else if cont {
                    indent > base
                } else if in_paren {
                    indent >= base
                } else {
                    indent == base
                }
            };
            let mut lines = vec![(t.line, t.indent)];
            lines.extend(t.cont_lines.iter().copied());
            for (line, indent) in lines {
                if !ok(indent) {
                    let want = if closing { base.saturating_sub(4) } else { base };
                    let d = mismatch(line, indent, want, !cont && !in_paren, cont, &stack);
                    // 上一行最后一个记号（隔着换行）。
                    let prev = tokens[..i].iter().rev().find(|p| p.tok != Tok::NL);
                    return Some(match crate::habits::colon_block(prev).filter(|_| indent > want) {
                        Some(h) => d.hint(h),
                        None => d,
                    });
                }
            }
        }
        if let Tok::P(p) = t.tok {
            match p {
                P::LBrace | P::LParen | P::LBracket => stack.push(Open { kind: p, line: t.line, col: t.col }),
                P::RBrace | P::RParen | P::RBracket => {
                    let want = match p {
                        P::RBrace => P::LBrace,
                        P::RParen => P::LParen,
                        _ => P::LBracket,
                    };
                    match stack.pop() {
                        Some(o) if o.kind == want => {}
                        Some(o) => {
                            return Some(
                                Diag::new(
                                    "X0013",
                                    t.line,
                                    t.col,
                                    format!(
                                        "`{0}` does not match the `{3}` opened on line {1}, column {2}",
                                        p.as_str(),
                                        o.line,
                                        o.col,
                                        o.kind.as_str()
                                    ),
                                )
                                .hint(format!("close the `{1}` on line {0} with `{2}`", o.line, o.kind.as_str(), closer(o.kind))),
                            )
                        }
                        None => {
                            return Some(
                                Diag::new("X0013", t.line, t.col, format!("extra `{}`: there is nothing open to close", p.as_str()))
                                    .hint("remove it, or check for a missing opening bracket before it"),
                            )
                        }
                    }
                }
                _ => {}
            }
        }
    }
    stack.last().map(|o| {
        Diag::new("X0014", o.line, o.col, format!("the `{1}` opened on line {0} is never closed", o.line, o.kind.as_str()))
            .hint(format!("add `{}` where its block ends", closer(o.kind)))
    })
}

fn closer(p: P) -> &'static str {
    match p {
        P::LBrace => "}",
        P::LParen => ")",
        _ => "]",
    }
}

fn mismatch(line: u32, actual: u32, want: u32, exact: bool, cont: bool, stack: &[Open]) -> Diag {
    if cont {
        return Diag::new(
            "X0012",
            line,
            1,
            format!("a continuation line must be indented one level more than its statement: at least {} spaces, found {}", want + 4, actual),
        )
        .hint("a line that starts with compensate, after or \\\\ belongs to the statement above; indent it 4 more spaces");
    }
    if !exact {
        return Diag::new("X0012", line, 1, format!("a line inside brackets cannot be indented less than its block: at least {want} spaces, found {actual}"));
    }
    if actual < want && actual % 4 == 0 {
        if let Some(o) = stack.iter().rev().find(|o| o.kind == P::LBrace) {
            return Diag::new(
                "X0012",
                line,
                1,
                format!("the indentation of line {line} says that the block opened on line {} has ended, but its }} is missing", o.line),
            )
            .hint(format!("add }} before line {line}, or indent line {line} to {want} spaces"));
        }
    }
    if actual > want {
        return Diag::new("X0012", line, 1, format!("line {line} is indented too far: expected {want} spaces, found {actual}"))
            .hint("remove the extra indentation, or check for a missing { above");
    }
    Diag::new("X0012", line, 1, format!("line {line} must be indented {want} spaces, found {actual}"))
        .hint("indent 4 spaces per level; the indentation must match the nesting of the braces")
}
