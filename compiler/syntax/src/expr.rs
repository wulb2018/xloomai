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

/// `within` 的预算之后遇到逗号，逗号后面是 `a`、`b`：预算是否到此为止，逗号属于外面的参数表、列表或记录。
/// 后面是具名参数（`f(a: pay g() within 1s, b: 2)`），或者是末尾逗号，都算到此为止。
pub fn within_ends(a: &Tok, b: &Tok) -> bool {
    match a {
        Tok::Ident(_) => *b == Tok::P(P::Colon),
        Tok::P(P::RParen | P::RBracket | P::RBrace) | Tok::NL => true,
        _ => false,
    }
}

impl Parser {
    pub(crate) fn expr(&mut self) -> PResult<Expr> {
        self.nested(Self::logic)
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
                        Diag::new("X0301", pos.line, pos.col, "`and` and `or` cannot be mixed in one chain")
                            .hint("add parentheses to show which part goes first, such as (a and b) or c"),
                    );
                }
                _ => {}
            }
            self.longer()?;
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
                Diag::new("X0301", lhs.pos.line, lhs.pos.col, "`not` applies only to the item right after it, so it cannot stand in front of a comparison")
                    .hint("to negate the whole comparison, write not (a == b), or use !="),
            );
        }
        self.bump();
        let rhs = self.arith()?;
        let mut e = bin(op, lhs, rhs);
        if self.cmp_op().is_some() {
            let pos = self.pos();
            self.error(
                Diag::new("X0302", pos.line, pos.col, "comparisons and ranges cannot be chained")
                    .hint("split it into two comparisons joined with and, such as a < b and b < c"),
            );
            while let Some(op) = self.cmp_op() {
                self.longer()?;
                self.bump();
                let rhs = self.arith()?;
                e = bin(op, e, rhs);
            }
        }
        Ok(e)
    }

    /// 现在的 `|` 后面紧跟着另一个 `|`：是别的语言的 `||`，不是按位或。
    fn at_or_or(&self) -> bool {
        let (a, b) = (self.cur(), self.peek_at(1));
        *self.peek_n(1) == Tok::P(P::Pipe) && a.line == b.line && a.end == b.start
    }

    /// 第 3 层：加减、乘除、移位各一类，按位与、或、异或各一类，同一串里只能用一类。
    fn arith(&mut self) -> PResult<Expr> {
        let mut lhs = self.unary()?;
        let mut group: Option<(BinOp, BinOp)> = None;
        let mut reported = false;
        loop {
            let op = match self.peek() {
                Tok::P(P::Plus) => BinOp::Add,
                Tok::P(P::Minus) => BinOp::Sub,
                Tok::P(P::Star) => BinOp::Mul,
                Tok::P(P::Slash) => BinOp::Div,
                Tok::P(P::Percent) => BinOp::Rem,
                Tok::P(P::Amp) => BinOp::BitAnd,
                Tok::P(P::Pipe) if !self.at_or_or() => BinOp::BitOr,
                Tok::P(P::Caret) => BinOp::BitXor,
                Tok::P(P::Shl) => BinOp::Shl,
                Tok::P(P::Shr) => BinOp::Shr,
                _ => break,
            };
            // 每一类用它的第一个运算符代表。
            let kind = match op {
                BinOp::Sub => BinOp::Add,
                BinOp::Div | BinOp::Rem => BinOp::Mul,
                BinOp::Shr => BinOp::Shl,
                _ => op,
            };
            if let Some((_, prev)) = group.filter(|(g, _)| *g != kind && !reported) {
                reported = true;
                let pos = self.pos();
                let d = if prev.is_bit() || op.is_bit() {
                    Diag::new("X0301", pos.line, pos.col, format!("`{}` cannot follow `{}` without parentheses", op.as_str(), prev.as_str()))
                        .hint("add parentheses to show which part is computed first, such as (a << 8) | b")
                } else {
                    Diag::new("X0301", pos.line, pos.col, "`+` `-` and `*` `/` `%` cannot be mixed in one chain").hint("add parentheses to show which part goes first, such as a + (b * c)")
                };
                self.error(d);
            }
            group = Some((kind, op));
            self.longer()?;
            self.bump();
            let rhs = self.unary()?;
            lhs = bin(op, lhs, rhs);
        }
        Ok(lhs)
    }

    /// 第 4 层：前缀 `-`、`~`、`not`、`do`、`pay`、`wait`。
    fn unary(&mut self) -> PResult<Expr> {
        let pos = self.pos();
        let kind = match self.peek() {
            Tok::P(P::Minus) => {
                self.bump();
                ExprKind::Unary { op: UnOp::Neg, operand: Box::new(self.nested(Self::unary)?) }
            }
            Tok::P(P::Tilde) => {
                self.bump();
                ExprKind::Unary { op: UnOp::BitNot, operand: Box::new(self.nested(Self::unary)?) }
            }
            Tok::Kw(Kw::Not) => {
                self.bump();
                ExprKind::Unary { op: UnOp::Not, operand: Box::new(self.nested(Self::unary)?) }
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
                        if self.at_p(P::Comma) && !within_ends(self.peek_n(1), self.peek_n(2)) {
                            self.bump();
                            continue;
                        }
                        break;
                    }
                } else {
                    self.error(
                        Diag::new("X0420", pos.line, pos.col, "`pay` needs `within` and a budget")
                            .hint("for example pay model.ask(prompt) within 2000tok, 8s"),
                    );
                }
                ExprKind::Pay { call: Box::new(call), within }
            }
            Tok::Kw(Kw::Wait) => {
                self.bump();
                let field = self.arith()?;
                if !self.eat_p(P::NotEq) {
                    self.error(
                        Diag::new("X0033", pos.line, pos.col, "the only form of `wait` with a result is `wait membrane.field != old_value`")
                            .hint("waiting for some time has no result; write it on its own line: wait 100ms"),
                    );
                    return Ok(field);
                }
                let old = self.arith()?;
                self.wait_field(field, old)?
            }
            _ => return self.postfix(),
        };
        Ok(Expr { kind, pos })
    }

    /// `wait 膜.字段 != 旧值` 后面的时限。
    pub(crate) fn wait_field(&mut self, field: Expr, old: Expr) -> PResult<ExprKind> {
        let within = if self.eat_kw(Kw::Within) { Some(Box::new(self.arith()?)) } else { None };
        Ok(ExprKind::WaitField { field: Box::new(field), old: Box::new(old), within })
    }

    /// 第 5 层：后缀。
    fn postfix(&mut self) -> PResult<Expr> {
        let mut e = self.primary()?;
        loop {
            if matches!(self.peek(), Tok::P(P::Dot | P::LParen | P::LBracket | P::Question)) {
                self.longer()?;
            }
            let pos = e.pos;
            let kind = match self.peek() {
                Tok::P(P::Dot) => {
                    self.bump();
                    let name = self.ident("a field or method name")?;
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
                    self.expect_p(P::RBracket, "`]`")?;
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
                    let n = self.ident("an argument name")?;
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
            self.expect_p(P::RParen, "`)` or `,`")?;
        }
        if out.len() >= 2 {
            if let Some(a) = out.iter().find(|a| a.name.is_none()) {
                let pos = a.value.pos;
                self.error(
                    Diag::new("X0201", pos.line, pos.col, format!("a call with {} arguments must name every one of them", out.len()))
                        .hint("write name: value, such as move(x: 1, y: 2)"),
                );
            }
        }
        Ok(out)
    }

    /// 从当前位置起，`名字 { . 名字 }` 之后紧跟 `{`，并且最后一段是 UpperCamel，就是记录字面量。
    pub(crate) fn at_record_lit(&self, mut k: usize) -> bool {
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
            Tok::Kw(Kw::Reweave) => self.reweave_expr()?,
            Tok::Kw(Kw::Weave) => {
                if self.test_depth == 0 {
                    self.error(
                        Diag::new("X0030", pos.line, pos.col, "`weave Strand` can only be used in a `test` block")
                            .hint("in a strand, the weave block is written `weave { ... }`; in a test, `weave Strand` weaves a strand (testing.md 3.1)"),
                    );
                }
                self.bump();
                let mut path = vec![self.ident("the name of a strand")?];
                while matches!(self.peek(), Tok::P(P::Dot)) {
                    self.bump();
                    path.push(self.ident("the name of a strand")?);
                }
                let key = if self.eat_kw(Kw::As) { Some(self.ident("the key name for the other strand")?) } else { None };
                ExprKind::Weave { strand: path, key }
            }
            Tok::Ident(name) if name != "_" => {
                if self.at_record_lit(0) {
                    return self.record_lit();
                }
                self.bump();
                ExprKind::Name(name)
            }
            Tok::P(P::LParen) => {
                self.bump();
                if self.eat_p(P::RParen) {
                    return Ok(Expr { kind: ExprKind::Unit, pos });
                }
                let e = self.expr()?;
                self.expect_p(P::RParen, "`)`")?;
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
                self.expect_p(P::RBracket, "`]` or `,`")?;
                ExprKind::List(items)
            }
            Tok::P(P::Pipe) => {
                self.bump();
                let mut params = Vec::new();
                if !self.at_p(P::Pipe) {
                    loop {
                        params.push(self.value_name("lambda parameter")?);
                        if !self.eat_p(P::Comma) {
                            break;
                        }
                    }
                }
                self.expect_p(P::Pipe, "`|`")?;
                let body = self.expr()?;
                ExprKind::Lambda { params, body: Box::new(body) }
            }
            Tok::Kw(Kw::If) => return self.if_expr(),
            Tok::Kw(Kw::Match) => return self.match_expr(),
            Tok::Kw(Kw::Together) => return self.together_expr(),
            Tok::Kw(Kw::Fire) => {
                self.error(Diag::new("X0020", pos.line, pos.col, "expected an expression, found keyword `fire`").hint(
                    "`fire` cannot be inside another expression. To use its result, write `const name = fire call`, then compensate on the next line; to do several at once, make it an item of `together`",
                ));
                return Err(());
            }
            _ => return self.fail("an expression"),
        };
        Ok(Expr { kind, pos })
    }

    fn record_lit(&mut self) -> PResult<Expr> {
        let pos = self.pos();
        let mut ty = vec![self.ident("a type name")?];
        while self.eat_p(P::Dot) {
            ty.push(self.ident("a type name")?);
        }
        self.expect_p(P::LBrace, "`{`")?;
        let mut fields = Vec::new();
        let mut rest = None;
        self.skip_nl();
        while !self.eat_p(P::RBrace) {
            if self.at_p(P::DotDot) {
                let dots = self.bump();
                if self.eat_p(P::Dot) {
                    self.error(Diag::new("X0020", dots.line, dots.col, "a record update starts with `..`")
                        .hint("write `..old` with two dots")
                        .fix(crate::Fix { line: dots.line, col: dots.col, len: 3, replace: "..".into() }));
                }
                rest = Some(Box::new(self.expr()?));
                self.eat_p(P::Comma);
                self.skip_nl();
                if !self.eat_p(P::RBrace) {
                    self.error(Diag::new("X0020", dots.line, dots.col, "`..` goes last").hint("write changed fields first, then `..old`"));
                    return Err(());
                }
                break;
            }
            let name = self.value_name("field")?;
            self.expect_p(P::Colon, "`:`")?;
            let value = self.expr()?;
            fields.push((name, value));
            let more = self.eat_p(P::Comma);
            self.skip_nl();
            if !more {
                self.expect_p(P::RBrace, "`}` or `,`")?;
                break;
            }
        }
        Ok(Expr { kind: ExprKind::Record { ty, fields, rest }, pos })
    }

    fn if_expr(&mut self) -> PResult<Expr> {
        let pos = self.pos();
        self.bump();
        let mut arms = Vec::new();
        loop {
            arms.push((self.cond()?, self.branch_value()?));
            if !self.eat_kw(Kw::Else) {
                self.error(Diag::new("X0035", pos.line, pos.col, "`if` used as a value needs an `else`")
                    .hint("add `else { value }`; without it there is no value when the condition is false"));
                return Err(());
            }
            self.longer()?;
            if !self.eat_kw(Kw::If) {
                let else_ = Box::new(self.branch_value()?);
                return Ok(Expr { pos, kind: ExprKind::If { arms, else_ } });
            }
        }
    }

    fn branch_value(&mut self) -> PResult<Expr> {
        self.expect_p(P::LBrace, "`{`")?;
        self.skip_nl();
        if matches!(self.peek(), Tok::Kw(Kw::Return | Kw::Const | Kw::Var | Kw::Set | Kw::While | Kw::For
            | Kw::Break | Kw::Continue | Kw::Trial | Kw::Hold | Kw::During | Kw::Require | Kw::Expect | Kw::Fire
            | Kw::Provide | Kw::Draft | Kw::Apply)) {
            let p = self.pos();
            self.error(Diag::new("X0020", p.line, p.col, "each branch of an if used as a value is one expression")
                .hint("to run statements, write the `if` on its own line and change a `var`"));
            return Err(());
        }
        let value = self.expr()?;
        self.skip_nl();
        self.expect_p(P::RBrace, "`}`")?;
        Ok(value)
    }

    fn match_expr(&mut self) -> PResult<Expr> {
        let pos = self.pos();
        self.bump();
        let scrutinee = self.expr()?;
        self.expect_p(P::LBrace, "`{`")?;
        self.expect_nl()?;
        let mut arms = Vec::new();
        loop {
            self.skip_nl();
            if self.eat_p(P::RBrace) {
                break;
            }
            let pat = self.pattern()?;
            let guard = if self.eat_kw(Kw::If) { Some(self.expr()?) } else { None };
            self.expect_p(P::FatArrow, "`=>`")?;
            let body = if self.at_p(P::LBrace) { ArmBody::Block(self.block()?) } else { ArmBody::Expr(self.expr()?) };
            self.expect_nl()?;
            arms.push(Arm { pat, guard, body });
        }
        Ok(Expr { kind: ExprKind::Match { scrutinee: Box::new(scrutinee), arms }, pos })
    }

    /// `together { 名字: 表达式 ... }` 或 `together for x in 列表 [limit N] { 表达式 }`（6.7）。
    /// `together` 的一项做的事：一个表达式，或者 `fire 调用 compensate 补救`。
    fn branch(&mut self) -> PResult<Expr> {
        if *self.peek() != Tok::Kw(Kw::Fire) {
            return self.expr();
        }
        let pos = self.pos();
        let StmtKind::Fire { action, compensate, after_quiet, .. } = self.fire()? else { unreachable!("fire() only returns Fire") };
        if after_quiet {
            self.error(
                Diag::new("X0031", pos.line, pos.col, "a fire with `after quiet` runs only once the strand is quiet and has no result, so it cannot be an item of `together`")
                    .hint("remove `after quiet`, or write this fire on a line of its own"),
            );
        }
        let kind = ExprKind::Fire { action: Box::new(action), compensate: compensate.map(Box::new) };
        Ok(Expr { kind, pos })
    }

    fn together_expr(&mut self) -> PResult<Expr> {
        let pos = self.pos();
        if self.block_depth == 0 {
            self.error(
                Diag::new("X0028", pos.line, pos.col, "`together` can only be used in a block of statements (the body of a function, tool or weave)")
                    .hint("constants at the top level and initial values of fields cannot do several things at once; move it into the weave block or a function"),
            );
        }
        self.bump();
        if self.eat_kw(Kw::For) {
            let var = self.value_name("loop variable")?;
            self.expect_kw(Kw::In)?;
            let iter = self.expr()?;
            let limit = if self.at_ident("limit") {
                self.bump();
                Some(Box::new(self.expr()?))
            } else {
                None
            };
            self.expect_p(P::LBrace, "`{`")?;
            self.expect_nl()?;
            self.skip_nl();
            let body = self.branch()?;
            self.expect_nl()?;
            self.skip_nl();
            if !self.eat_p(P::RBrace) {
                return self.fail("`}` (the block of together for holds exactly one expression)");
            }
            let kind = ExprKind::TogetherFor { var, iter: Box::new(iter), limit, body: Box::new(body) };
            return Ok(Expr { kind, pos });
        }
        self.expect_p(P::LBrace, "`{` or `for`")?;
        let mut items: Vec<(Ident, Expr)> = Vec::new();
        if !self.at_p(P::RBrace) {
            self.expect_nl()?;
        }
        loop {
            self.skip_nl();
            if self.eat_p(P::RBrace) {
                break;
            }
            if *self.peek() == Tok::Eof {
                return self.fail("`}`");
            }
            if matches!(self.peek(), Tok::Doc(_)) {
                let d = self.docs();
                self.dangling_doc(&d);
                continue;
            }
            let name = self.value_name("together item")?;
            self.expect_p(P::Colon, "`:` (each item of together is written name: expression)")?;
            let value = self.branch()?;
            self.expect_nl()?;
            if items.iter().any(|(n, _)| n.name == name.name) {
                self.error(
                    Diag::new("X0431", name.pos.line, name.pos.col, format!("`together` already has an item named `{}`", name.name))
                        .hint("the name of an item becomes a field of the result, so it must be unique"),
                );
            }
            items.push((name, value));
        }
        if items.is_empty() {
            self.error(Diag::new("X0020", pos.line, pos.col, "a `together` block needs at least one item").hint("write each item as name: expression"));
        }
        Ok(Expr { kind: ExprKind::Together(items), pos })
    }

    pub(crate) fn pattern(&mut self) -> PResult<Pattern> {
        self.nested(Self::pattern_inner)
    }

    /// `甲 | 乙 | 丙`，或者只有一个。
    fn pattern_inner(&mut self) -> PResult<Pattern> {
        let first = self.pattern_one()?;
        if !self.at_p(P::Pipe) || self.at_or_or() {
            return Ok(first);
        }
        let mut all = vec![first];
        while self.at_p(P::Pipe) && !self.at_or_or() {
            self.longer()?;
            self.bump();
            all.push(self.pattern_one()?);
        }
        Ok(Pattern::Or(all))
    }

    /// 一个字面量后面可以接 `..`、`..=` 和另一个字面量，是一段范围。
    fn pattern_lit(&mut self) -> PResult<Pattern> {
        let lo = self.unary()?;
        let incl = match self.peek() {
            Tok::P(P::DotDot) => false,
            Tok::P(P::DotDotEq) => true,
            _ => return Ok(Pattern::Lit(lo)),
        };
        let at = self.pos();
        self.bump();
        let lit = |t: &Tok| matches!(t, Tok::Int(_) | Tok::Float(_) | Tok::Char(_));
        if !(lit(self.peek()) || self.at_p(P::Minus) && lit(self.peek_n(1))) {
            self.error(
                Diag::new("X0020", at.line, at.col, "a range in a pattern needs both ends")
                    .hint("write both, such as `1..10` or `'a'..='z'`; for an open range use a condition, such as `n if n >= 90`"),
            );
            return Err(());
        }
        let hi = self.unary()?;
        Ok(Pattern::Range { lo, hi, incl })
    }

    /// `类型 {` 已经读到 `{` 之前。
    fn pattern_record(&mut self, ty: Vec<Ident>) -> PResult<Pattern> {
        self.bump();
        let (mut fields, mut rest): (Vec<(Ident, Pattern)>, bool) = (Vec::new(), false);
        loop {
            self.skip_nl();
            if self.eat_p(P::RBrace) {
                break;
            }
            if rest {
                return self.fail("`}` (`..` must come last)");
            }
            if self.eat_p(P::DotDot) {
                rest = true;
            } else {
                let name = self.ident("a field name")?;
                if fields.iter().any(|(n, _)| n.name == name.name) {
                    self.error(Diag::new("X0172", name.pos.line, name.pos.col, format!("field `{}` appears twice in this pattern", name.name)));
                }
                let pat = if self.eat_p(P::Colon) { self.pattern()? } else { Pattern::Name { path: vec![name.clone()], args: None } };
                fields.push((name, pat));
            }
            let more = self.eat_p(P::Comma);
            self.skip_nl();
            if !more {
                self.expect_p(P::RBrace, "`}` or `,`")?;
                break;
            }
        }
        Ok(Pattern::Record { ty, fields, rest })
    }

    fn pattern_list(&mut self) -> PResult<Pattern> {
        let pos = self.pos();
        self.bump();
        let (mut items, mut rest): (Vec<Pattern>, Option<(usize, Option<Ident>)>) = (Vec::new(), None);
        while !self.at_p(P::RBracket) {
            if self.at_p(P::DotDot) {
                let at = self.pos();
                self.bump();
                let name = if matches!(self.peek(), Tok::Ident(n) if n != "_") { Some(self.ident("a name")?) } else { None };
                if rest.is_some() {
                    self.error(Diag::new("X0020", at.line, at.col, "a list pattern can have only one `..`").hint("keep one `..`; check the other part inside the branch"));
                }
                rest = Some((items.len(), name));
            } else {
                items.push(self.pattern()?);
            }
            if !self.eat_p(P::Comma) {
                break;
            }
        }
        self.expect_p(P::RBracket, "`]` or `,`")?;
        Ok(Pattern::List { items, rest, pos })
    }

    fn pattern_one(&mut self) -> PResult<Pattern> {
        let pos = self.pos();
        match self.peek().clone() {
            Tok::Ident(n) if n == "_" => {
                self.bump();
                Ok(Pattern::Wild(pos))
            }
            Tok::Str(_) | Tok::Kw(Kw::True | Kw::False) => Ok(Pattern::Lit(self.primary()?)),
            Tok::Int(_) | Tok::Float(_) | Tok::Char(_) => self.pattern_lit(),
            Tok::P(P::Minus) if matches!(self.peek_n(1), Tok::Int(_) | Tok::Float(_)) => self.pattern_lit(),
            Tok::P(P::LBracket) => self.pattern_list(),
            // 圆括号只用来分组，里面可以换行。
            Tok::P(P::LParen) => {
                self.bump();
                let p = self.pattern()?;
                self.expect_p(P::RParen, "`)`")?;
                Ok(p)
            }
            Tok::Ident(_) => {
                let mut path = vec![self.ident("a pattern")?];
                while self.eat_p(P::Dot) {
                    path.push(self.ident("a case name")?);
                }
                if self.at_p(P::LBrace) && path.last().is_some_and(|p| is_upper_camel(&p.name)) {
                    return self.pattern_record(path);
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
                    self.expect_p(P::RParen, "`)`")?;
                    Some(ps)
                } else {
                    None
                };
                Ok(Pattern::Name { path, args })
            }
            _ => self.fail("a pattern (_, a literal or a case name)"),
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
                    sub.test_file = self.test_file;
                    sub.test_depth = self.test_depth;
                    sub.block_depth = self.block_depth;
                    sub.nest = self.nest;
                    if *sub.peek() == Tok::NL || *sub.peek() == Tok::Eof {
                        self.error(Diag::new("X0006", line, col, "the interpolation `\\{}` has no expression"));
                        return Err(());
                    }
                    let e = sub.expr();
                    if e.is_ok() {
                        sub.skip_nl();
                        if *sub.peek() != Tok::Eof {
                            let _ = sub.fail::<()>("the `}` that ends the interpolation");
                        }
                    }
                    self.tall = self.tall.max(sub.tall);
                    let failed = !sub.diags.is_empty();
                    for d in sub.diags {
                        self.error(d);
                    }
                    if sub.gave_up {
                        self.stop();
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
