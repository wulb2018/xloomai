//! 表达式与模式（spec/grammar.md 6.5、6.6 节）。

use crate::ast::*;
use crate::diag::Diag;
use crate::lexer::lex_fragment;
use crate::parser::{is_upper_camel, PResult, Parser};
use crate::token::{Kw, StrPart, Tok, P};

fn bin(op: BinOp, lhs: Expr, rhs: Expr) -> Expr {
    let pos = lhs.pos;
    Expr { kind: ExprKind::Binary { op, lhs: Box::new(lhs), rhs: Box::new(rhs) }, pos }
}

impl Parser {
    pub(crate) fn expr(&mut self) -> PResult<Expr> {
        self.logic()
    }

    /// 第 1 层：`and` / `or`，同一串里只能用一种。
    fn logic(&mut self) -> PResult<Expr> {
        let mut lhs = self.cmp()?;
        let mut first = None;
        let mut reported = false;
        loop {
            let (kw, op) = match self.peek() {
                Tok::Kw(Kw::And) => (Kw::And, BinOp::And),
                Tok::Kw(Kw::Or) => (Kw::Or, BinOp::Or),
                _ => break,
            };
            let pos = self.pos();
            match first {
                None => first = Some(kw),
                Some(f) if f != kw && !reported => {
                    reported = true;
                    self.error(
                        Diag::new("X0301", pos.line, pos.col, "`and` 和 `or` 不能混在同一串里")
                            .hint("用括号写明先算哪部分，例如 (a and b) or c"),
                    );
                }
                _ => {}
            }
            self.bump();
            let rhs = self.cmp()?;
            lhs = bin(op, lhs, rhs);
        }
        Ok(lhs)
    }

    fn cmp_op(&self) -> Option<BinOp> {
        Some(match self.peek() {
            Tok::P(P::EqEq) => BinOp::Eq,
            Tok::P(P::NotEq) => BinOp::Ne,
            Tok::P(P::Lt) => BinOp::Lt,
            Tok::P(P::Le) => BinOp::Le,
            Tok::P(P::Gt) => BinOp::Gt,
            Tok::P(P::Ge) => BinOp::Ge,
            Tok::P(P::DotDot) => BinOp::Range,
            Tok::P(P::DotDotEq) => BinOp::RangeIncl,
            _ => return None,
        })
    }

    /// 第 2 层：比较与范围，不能连写。
    fn cmp(&mut self) -> PResult<Expr> {
        let lhs = self.arith()?;
        let Some(op) = self.cmp_op() else { return Ok(lhs) };
        if matches!(lhs.kind, ExprKind::Unary { op: UnOp::Not, .. }) {
            self.error(
                Diag::new("X0301", lhs.pos.line, lhs.pos.col, "`not` 只作用于紧跟的一项，不能直接放在比较前面")
                    .hint("要对整个比较取反，写成 not (a == b)；或者直接用 !="),
            );
        }
        self.bump();
        let rhs = self.arith()?;
        let mut e = bin(op, lhs, rhs);
        if self.cmp_op().is_some() {
            let pos = self.pos();
            self.error(
                Diag::new("X0302", pos.line, pos.col, "比较和范围不能连写")
                    .hint("拆成两个比较再用 and 连接，例如 a < b and b < c"),
            );
            while let Some(op) = self.cmp_op() {
                self.bump();
                let rhs = self.arith()?;
                e = bin(op, e, rhs);
            }
        }
        Ok(e)
    }

    /// 第 3 层：加法类与乘法类，同一串里只能用一类。
    fn arith(&mut self) -> PResult<Expr> {
        let mut lhs = self.unary()?;
        let mut group: Option<bool> = None;
        let mut reported = false;
        loop {
            let op = match self.peek() {
                Tok::P(P::Plus) => BinOp::Add,
                Tok::P(P::Minus) => BinOp::Sub,
                Tok::P(P::Star) => BinOp::Mul,
                Tok::P(P::Slash) => BinOp::Div,
                Tok::P(P::Percent) => BinOp::Rem,
                _ => break,
            };
            let mul = matches!(op, BinOp::Mul | BinOp::Div | BinOp::Rem);
            if group.is_some_and(|g| g != mul) && !reported {
                reported = true;
                let pos = self.pos();
                self.error(
                    Diag::new("X0301", pos.line, pos.col, "加减和乘除不能混在同一串里")
                        .hint("用括号写明先算哪部分，例如 a + (b * c)"),
                );
            }
            group.get_or_insert(mul);
            self.bump();
            let rhs = self.unary()?;
            lhs = bin(op, lhs, rhs);
        }
        Ok(lhs)
    }

    /// 第 4 层：前缀 `-`、`not`、`do`、`pay`。
    fn unary(&mut self) -> PResult<Expr> {
        let pos = self.pos();
        let kind = match self.peek() {
            Tok::P(P::Minus) => {
                self.bump();
                ExprKind::Unary { op: UnOp::Neg, operand: Box::new(self.unary()?) }
            }
            Tok::Kw(Kw::Not) => {
                self.bump();
                ExprKind::Unary { op: UnOp::Not, operand: Box::new(self.unary()?) }
            }
            Tok::Kw(Kw::Do) => {
                self.bump();
                ExprKind::Do(Box::new(self.postfix()?))
            }
            Tok::Kw(Kw::Pay) => {
                self.bump();
                let call = self.postfix()?;
                let mut within = Vec::new();
                if self.eat_kw(Kw::Within) {
                    loop {
                        within.push(self.expr()?);
                        // `f(a: pay g() within 1s, b: 2)`：逗号后面是具名参数时，预算到此为止。
                        let named_next = matches!(self.peek_n(1), Tok::Ident(_)) && *self.peek_n(2) == Tok::P(P::Colon);
                        if self.at_p(P::Comma) && !named_next {
                            self.bump();
                            continue;
                        }
                        break;
                    }
                } else {
                    self.error(
                        Diag::new("X0420", pos.line, pos.col, "`pay` 必须带 `within` 写明预算")
                            .hint("例如 pay model.ask(prompt) within 2000tok, 8s"),
                    );
                }
                ExprKind::Pay { call: Box::new(call), within }
            }
            _ => return self.postfix(),
        };
        Ok(Expr { kind, pos })
    }

    /// 第 5 层：后缀。
    fn postfix(&mut self) -> PResult<Expr> {
        let mut e = self.primary()?;
        loop {
            let pos = e.pos;
            let kind = match self.peek() {
                Tok::P(P::Dot) => {
                    self.bump();
                    let name = self.ident("字段或方法名")?;
                    ExprKind::Field { base: Box::new(e), name }
                }
                Tok::P(P::LParen) => {
                    self.bump();
                    let args = self.args()?;
                    ExprKind::Call { callee: Box::new(e), args }
                }
                Tok::P(P::LBracket) => {
                    self.bump();
                    let mut args = vec![self.expr()?];
                    while self.eat_p(P::Comma) {
                        if self.at_p(P::RBracket) {
                            break;
                        }
                        args.push(self.expr()?);
                    }
                    self.expect_p(P::RBracket, " `]`")?;
                    ExprKind::Index { base: Box::new(e), args }
                }
                Tok::P(P::Question) => {
                    self.bump();
                    let context = if matches!(self.peek(), Tok::Str(_)) { Some(Box::new(self.primary()?)) } else { None };
                    ExprKind::Try { inner: Box::new(e), context }
                }
                _ => break,
            };
            e = Expr { kind, pos };
        }
        Ok(e)
    }

    fn args(&mut self) -> PResult<Vec<Arg>> {
        let mut out = Vec::new();
        if !self.eat_p(P::RParen) {
            loop {
                let name = if matches!(self.peek(), Tok::Ident(_)) && *self.peek_n(1) == Tok::P(P::Colon) {
                    let n = self.ident("参数名")?;
                    self.bump();
                    Some(n)
                } else {
                    None
                };
                let value = self.expr()?;
                out.push(Arg { name, value });
                if self.eat_p(P::Comma) {
                    if self.at_p(P::RParen) {
                        break;
                    }
                    continue;
                }
                break;
            }
            self.expect_p(P::RParen, " `)` 或 `,`")?;
        }
        if out.len() >= 2 {
            if let Some(a) = out.iter().find(|a| a.name.is_none()) {
                let pos = a.value.pos;
                self.error(
                    Diag::new("X0201", pos.line, pos.col, format!("有 {} 个参数的调用，每个参数都要写名字", out.len()))
                        .hint("写成 名字: 值，例如 move(x: 1, y: 2)"),
                );
            }
        }
        Ok(out)
    }

    /// 从当前位置起，`名字 { . 名字 }` 之后紧跟 `{`，并且最后一段是 UpperCamel，就是记录字面量。
    fn at_record_lit(&self) -> bool {
        let mut k = 0;
        loop {
            let Tok::Ident(name) = self.peek_n(k) else { return false };
            match self.peek_n(k + 1) {
                Tok::P(P::Dot) => k += 2,
                Tok::P(P::LBrace) => return is_upper_camel(name),
                _ => return false,
            }
        }
    }

    fn primary(&mut self) -> PResult<Expr> {
        let pos = self.pos();
        let kind = match self.peek().clone() {
            Tok::Int(s) => {
                self.bump();
                ExprKind::Int(s)
            }
            Tok::Float(s) => {
                self.bump();
                ExprKind::Float(s)
            }
            Tok::Qty { num, unit } => {
                self.bump();
                ExprKind::Qty { num, unit }
            }
            Tok::Str(parts) => {
                self.bump();
                ExprKind::Str(self.str_segs(parts)?)
            }
            Tok::MStr(s) => {
                self.bump();
                ExprKind::Str(vec![StrSeg::Lit(s)])
            }
            Tok::Char(c) => {
                self.bump();
                ExprKind::Char(c)
            }
            Tok::Kw(Kw::True) => {
                self.bump();
                ExprKind::Bool(true)
            }
            Tok::Kw(Kw::False) => {
                self.bump();
                ExprKind::Bool(false)
            }
            Tok::Kw(Kw::SelfKw) => {
                self.bump();
                ExprKind::SelfRef
            }
            Tok::Ident(name) if name != "_" => {
                if self.at_record_lit() {
                    return self.record_lit();
                }
                self.bump();
                ExprKind::Name(name)
            }
            Tok::P(P::LParen) => {
                self.bump();
                let e = self.expr()?;
                self.expect_p(P::RParen, " `)`")?;
                ExprKind::Paren(Box::new(e))
            }
            Tok::P(P::LBracket) => {
                self.bump();
                let mut items = Vec::new();
                while !self.at_p(P::RBracket) {
                    items.push(self.expr()?);
                    if !self.eat_p(P::Comma) {
                        break;
                    }
                }
                self.expect_p(P::RBracket, " `]` 或 `,`")?;
                ExprKind::List(items)
            }
            Tok::P(P::Pipe) => {
                self.bump();
                let mut params = Vec::new();
                if !self.at_p(P::Pipe) {
                    loop {
                        params.push(self.value_name("lambda 参数")?);
                        if !self.eat_p(P::Comma) {
                            break;
                        }
                    }
                }
                self.expect_p(P::Pipe, " `|`")?;
                let body = self.expr()?;
                ExprKind::Lambda { params, body: Box::new(body) }
            }
            Tok::Kw(Kw::Match) => return self.match_expr(),
            _ => return self.fail("表达式"),
        };
        Ok(Expr { kind, pos })
    }

    fn record_lit(&mut self) -> PResult<Expr> {
        let pos = self.pos();
        let mut ty = vec![self.ident("类型名")?];
        while self.eat_p(P::Dot) {
            ty.push(self.ident("类型名")?);
        }
        self.expect_p(P::LBrace, " `{`")?;
        let mut fields = Vec::new();
        self.skip_nl();
        while !self.eat_p(P::RBrace) {
            let name = self.value_name("字段")?;
            self.expect_p(P::Colon, " `:`")?;
            let value = self.expr()?;
            fields.push((name, value));
            let more = self.eat_p(P::Comma);
            self.skip_nl();
            if !more {
                self.expect_p(P::RBrace, " `}` 或 `,`")?;
                break;
            }
        }
        Ok(Expr { kind: ExprKind::Record { ty, fields }, pos })
    }

    fn match_expr(&mut self) -> PResult<Expr> {
        let pos = self.pos();
        self.bump();
        let scrutinee = self.expr()?;
        self.expect_p(P::LBrace, " `{`")?;
        self.expect_nl()?;
        let mut arms = Vec::new();
        loop {
            self.skip_nl();
            if self.eat_p(P::RBrace) {
                break;
            }
            let pat = self.pattern()?;
            self.expect_p(P::FatArrow, " `=>`")?;
            let body = if self.at_p(P::LBrace) { ArmBody::Block(self.block()?) } else { ArmBody::Expr(self.expr()?) };
            self.expect_nl()?;
            arms.push(Arm { pat, body });
        }
        Ok(Expr { kind: ExprKind::Match { scrutinee: Box::new(scrutinee), arms }, pos })
    }

    pub(crate) fn pattern(&mut self) -> PResult<Pattern> {
        let pos = self.pos();
        match self.peek().clone() {
            Tok::Ident(n) if n == "_" => {
                self.bump();
                Ok(Pattern::Wild(pos))
            }
            Tok::Int(_) | Tok::Float(_) | Tok::Str(_) | Tok::Char(_) | Tok::Kw(Kw::True | Kw::False) => {
                Ok(Pattern::Lit(self.primary()?))
            }
            Tok::P(P::Minus) if matches!(self.peek_n(1), Tok::Int(_) | Tok::Float(_)) => Ok(Pattern::Lit(self.unary()?)),
            Tok::Ident(_) => {
                let mut path = vec![self.ident("模式")?];
                while self.eat_p(P::Dot) {
                    path.push(self.ident("分支名")?);
                }
                let args = if self.eat_p(P::LParen) {
                    let mut ps = Vec::new();
                    if !self.at_p(P::RParen) {
                        loop {
                            ps.push(self.pattern()?);
                            if !self.eat_p(P::Comma) || self.at_p(P::RParen) {
                                break;
                            }
                        }
                    }
                    self.expect_p(P::RParen, " `)`")?;
                    Some(ps)
                } else {
                    None
                };
                Ok(Pattern::Name { path, args })
            }
            _ => self.fail("模式（_、字面量或分支名）"),
        }
    }

    /// 把字符串的各段转成表达式；插值部分在这里做词法和语法分析。
    fn str_segs(&mut self, parts: Vec<StrPart>) -> PResult<Vec<StrSeg>> {
        let mut out = Vec::new();
        for part in parts {
            match part {
                StrPart::Lit(s) => out.push(StrSeg::Lit(s)),
                StrPart::Interp { src, line, col } => {
                    let lexed = lex_fragment(&src, line, col);
                    if !lexed.diags.is_empty() {
                        for d in lexed.diags {
                            self.error(d);
                        }
                        return Err(());
                    }
                    let mut sub = Parser::new(lexed.tokens);
                    if *sub.peek() == Tok::NL || *sub.peek() == Tok::Eof {
                        self.error(Diag::new("X0006", line, col, "插值 `\\{}` 里没有表达式"));
                        return Err(());
                    }
                    let e = sub.expr();
                    if e.is_ok() {
                        sub.skip_nl();
                        if *sub.peek() != Tok::Eof {
                            let _ = sub.fail::<()>("插值的结尾 `}`");
                        }
                    }
                    let failed = !sub.diags.is_empty();
                    for d in sub.diags {
                        self.error(d);
                    }
                    match e {
                        Ok(e) if !failed => out.push(StrSeg::Interp(e)),
                        _ => return Err(()),
                    }
                }
            }
        }
        Ok(out)
    }
}
