//! 机器类型、算术和比较。窄整数除法和转换经 i32，恢复原位宽前检查边界。
use super::*;
use cranelift_codegen::ir::{
    condcodes::{FloatCC, IntCC},
    Block, MemFlags, SourceLoc, Value,
};

pub fn int(cc: x::IntCC) -> IntCC {
    use x::IntCC::*;
    match cc {
        Eq => IntCC::Equal,
        Ne => IntCC::NotEqual,
        Slt => IntCC::SignedLessThan,
        Sle => IntCC::SignedLessThanOrEqual,
        Sgt => IntCC::SignedGreaterThan,
        Sge => IntCC::SignedGreaterThanOrEqual,
        Ult => IntCC::UnsignedLessThan,
        Ule => IntCC::UnsignedLessThanOrEqual,
        Ugt => IntCC::UnsignedGreaterThan,
        Uge => IntCC::UnsignedGreaterThanOrEqual,
    }
}

pub fn float(cc: x::FloatCC) -> FloatCC {
    use x::FloatCC::*;
    match cc {
        Eq => FloatCC::Equal,
        Ne => FloatCC::NotEqual,
        Lt => FloatCC::LessThan,
        Le => FloatCC::LessThanOrEqual,
        Gt => FloatCC::GreaterThan,
        Ge => FloatCC::GreaterThanOrEqual,
    }
}

fn widen(b: &mut FunctionBuilder, v: Value, signed: bool) -> Value {
    if b.func.dfg.value_type(v).bits() >= 32 {
        v
    } else if signed {
        b.ins().sextend(I32, v)
    } else {
        b.ins().uextend(I32, v)
    }
}

// 一个函数内同一行的相同原因共用一个冷块。按首次出现的顺序输出，保持产物稳定。
#[derive(Default)]
pub struct Checks(pub Vec<((&'static str, SourceLoc), Block)>);

impl Checks {
    fn guard(&mut self, b: &mut FunctionBuilder, bad: Value, reason: &'static str) {
        let key = (reason, b.srcloc());
        // 同一行的都挨着，从后面找。
        let fail = match self.0.iter().rev().find(|(k, _)| *k == key) {
            Some((_, block)) => *block,
            None => {
                let block = b.create_block();
                b.set_cold_block(block);
                self.0.push((key, block));
                block
            }
        };
        let ok = b.create_block();
        b.ins().brif(bad, fail, &[], ok, &[]);
        b.switch_to_block(ok);
    }

    pub fn binary(
        &mut self,
        b: &mut FunctionBuilder,
        op: x::BinaryOp,
        a: Value,
        c: Value,
    ) -> Value {
        use x::BinaryOp::*;
        let t = b.func.dfg.value_type(a);
        if matches!(op, Sdiv | Srem | Udiv | Urem) {
            let zero = b.ins().icmp_imm(IntCC::Equal, c, 0);
            self.guard(b, zero, "integer divided by zero");
            if op == Sdiv && t.bits() >= 32 {
                let min = b
                    .ins()
                    .icmp_imm(IntCC::Equal, a, -(1_i128 << (t.bits() - 1)) as i64);
                let neg = b.ins().icmp_imm(IntCC::Equal, c, -1);
                let bad = b.ins().band(min, neg);
                self.guard(b, bad, "integer overflow");
            }
        }
        if t.bits() < 32 && matches!(op, Sdiv | Srem | Udiv | Urem | ImulS | ImulU) {
            let signed = matches!(op, Sdiv | Srem | ImulS);
            let l = widen(b, a, signed);
            let r = widen(b, c, signed);
            let v = match op {
                Sdiv => b.ins().sdiv(l, r),
                Srem => b.ins().srem(l, r),
                Udiv => b.ins().udiv(l, r),
                Urem => b.ins().urem(l, r),
                _ => b.ins().imul(l, r),
            };
            let short = b.ins().ireduce(t, v);
            let extended = widen(b, short, signed);
            let bad = b.ins().icmp(IntCC::NotEqual, extended, v);
            self.guard(b, bad, "integer overflow");
            return short;
        }
        let (value, overflow) = match op {
            IaddS => b.ins().sadd_overflow(a, c),
            IaddU => b.ins().uadd_overflow(a, c),
            IsubS => b.ins().ssub_overflow(a, c),
            IsubU => b.ins().usub_overflow(a, c),
            ImulS => b.ins().smul_overflow(a, c),
            ImulU => b.ins().umul_overflow(a, c),
            Iadd | Padd => return b.ins().iadd(a, c),
            Isub | Pdiff => return b.ins().isub(a, c),
            Imul => return b.ins().imul(a, c),
            Sdiv => return b.ins().sdiv(a, c),
            Srem => return b.ins().srem(a, c),
            Udiv => return b.ins().udiv(a, c),
            Urem => return b.ins().urem(a, c),
            Band => return b.ins().band(a, c),
            Bor => return b.ins().bor(a, c),
            Bxor => return b.ins().bxor(a, c),
            Ishl => return b.ins().ishl(a, c),
            Ushr => return b.ins().ushr(a, c),
            Sshr => return b.ins().sshr(a, c),
            Fadd => return b.ins().fadd(a, c),
            Fsub => return b.ins().fsub(a, c),
            Fmul => return b.ins().fmul(a, c),
            Fdiv => return b.ins().fdiv(a, c),
        };
        self.guard(b, overflow, "integer overflow");
        value
    }

    pub fn unary(&mut self, b: &mut FunctionBuilder, op: x::UnaryOp, a: Value) -> Value {
        use x::UnaryOp::*;
        match op {
            InegS => {
                let t = b.func.dfg.value_type(a);
                let zero = b.ins().iconst(t, 0);
                self.binary(b, x::BinaryOp::IsubS, zero, a)
            }
            Bnot => b.ins().bnot(a),
            Fneg => b.ins().fneg(a),
            Fnearest => b.ins().nearest(a),
            Ffloor => b.ins().floor(a),
            Fceil => b.ins().ceil(a),
            Ftrunc => b.ins().trunc(a),
            Fpromote => b.ins().fpromote(F64, a),
            Fdemote => b.ins().fdemote(F32, a),
            Ptoi | Itop => a,
        }
    }

    pub fn convert(
        &mut self,
        b: &mut FunctionBuilder,
        op: x::ConvertOp,
        t: ir::Type,
        a: Value,
    ) -> Value {
        use x::ConvertOp::*;
        match op {
            Sext => b.ins().sextend(t, a),
            Uext => b.ins().uextend(t, a),
            Itrunc => b.ins().ireduce(t, a),
            Stof | Utof => {
                let wide = widen(b, a, op == Stof);
                if op == Stof {
                    b.ins().fcvt_from_sint(t, wide)
                } else {
                    b.ins().fcvt_from_uint(t, wide)
                }
            }
            Ftos | Ftou => {
                // 对截向零后的值检查半开区间。边界是 2 的幂，可由 f32、f64 精确表示。
                let rounded = b.ins().trunc(a);
                let src = b.func.dfg.value_type(a);
                let bound = 2_f64.powi(t.bits() as i32 - i32::from(op == Ftos));
                let mut constant = |f: f64| {
                    if src == F32 {
                        b.ins().f32const(f as f32)
                    } else {
                        b.ins().f64const(f)
                    }
                };
                let lower = constant(if op == Ftos { -bound } else { 0.0 });
                let upper = constant(bound);
                let ge = b.ins().fcmp(FloatCC::GreaterThanOrEqual, rounded, lower);
                let lt = b.ins().fcmp(FloatCC::LessThan, rounded, upper);
                let ok = b.ins().band(ge, lt);
                let bad = b.ins().icmp_imm(IntCC::Equal, ok, 0);
                self.guard(b, bad, "the float does not fit in the integer type");
                let dst = if t.bits() < 32 { I32 } else { t };
                let v = if op == Ftos {
                    b.ins().fcvt_to_sint(dst, rounded)
                } else {
                    b.ins().fcvt_to_uint(dst, rounded)
                };
                if dst == t {
                    v
                } else {
                    b.ins().ireduce(t, v)
                }
            }
            Bitcast => b.ins().bitcast(t, MemFlags::new(), a),
        }
    }
}
