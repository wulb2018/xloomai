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
                                        "`{}` 关不上第 {} 行第 {} 列打开的 `{}`",
                                        p.as_str(),
                                        o.line,
                                        o.col,
                                        o.kind.as_str()
                                    ),
                                )
                                .hint(format!("第 {} 行的 `{}` 需要用 `{}` 来关", o.line, o.kind.as_str(), closer(o.kind))),
                            )
                        }
                        None => {
                            return Some(
                                Diag::new("X0013", t.line, t.col, format!("多出来的 `{}`：前面没有可以关闭的括号", p.as_str()))
                                    .hint("删掉它，或者检查前面是否少写了开括号"),
                            )
                        }
                    }
                }
                _ => {}
            }
        }
    }
    stack.last().map(|o| {
        Diag::new("X0014", o.line, o.col, format!("第 {} 行打开的 `{}` 到文件结束都没有关上", o.line, o.kind.as_str()))
            .hint(format!("在它的块结束处补上 `{}`", closer(o.kind)))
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
            format!("续接行要比所在的语句多缩进一层：至少 {} 个空格，实际 {} 个", want + 4, actual),
        )
        .hint("以 compensate、after、\\\\ 开头的行属于上一行的语句，要再缩进 4 个空格");
    }
    if !exact {
        return Diag::new("X0012", line, 1, format!("括号里折行的缩进不能比所在的块浅：至少 {want} 个空格，实际 {actual} 个"));
    }
    if actual < want && actual % 4 == 0 {
        if let Some(o) = stack.iter().rev().find(|o| o.kind == P::LBrace) {
            return Diag::new(
                "X0012",
                line,
                1,
                format!("第 {line} 行的缩进表明第 {} 行打开的块应在此之前结束，但缺少 }}", o.line),
            )
            .hint(format!("在第 {line} 行之前补上 }}，或者把第 {line} 行缩进到 {want} 个空格"));
        }
    }
    if actual > want {
        return Diag::new("X0012", line, 1, format!("第 {line} 行缩进过深：应为 {want} 个空格，实际 {actual} 个"))
            .hint("是否多写了缩进，或者上面少写了 {？");
    }
    Diag::new("X0012", line, 1, format!("第 {line} 行的缩进应为 {want} 个空格，实际 {actual} 个"))
        .hint("每层缩进 4 个空格，缩进必须与大括号的层数一致")
}
