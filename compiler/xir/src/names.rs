//! 指令名与枚举的对应，文本格式的读写共用。

use crate::ir::{BinaryOp, ConvertOp, FloatCC, IntCC, UnaryOp};

pub const BINARY: &[(&str, BinaryOp)] = &[
    ("iadd", BinaryOp::Iadd),
    ("isub", BinaryOp::Isub),
    ("imul", BinaryOp::Imul),
    ("iadd.s", BinaryOp::IaddS),
    ("isub.s", BinaryOp::IsubS),
    ("imul.s", BinaryOp::ImulS),
    ("iadd.u", BinaryOp::IaddU),
    ("isub.u", BinaryOp::IsubU),
    ("imul.u", BinaryOp::ImulU),
    ("sdiv", BinaryOp::Sdiv),
    ("srem", BinaryOp::Srem),
    ("udiv", BinaryOp::Udiv),
    ("urem", BinaryOp::Urem),
    ("band", BinaryOp::Band),
    ("bor", BinaryOp::Bor),
    ("bxor", BinaryOp::Bxor),
    ("ishl", BinaryOp::Ishl),
    ("ushr", BinaryOp::Ushr),
    ("sshr", BinaryOp::Sshr),
    ("fadd", BinaryOp::Fadd),
    ("fsub", BinaryOp::Fsub),
    ("fmul", BinaryOp::Fmul),
    ("fdiv", BinaryOp::Fdiv),
    ("padd", BinaryOp::Padd),
    ("pdiff", BinaryOp::Pdiff),
];

pub const UNARY: &[(&str, UnaryOp)] = &[
    ("ineg.s", UnaryOp::InegS),
    ("bnot", UnaryOp::Bnot),
    ("fneg", UnaryOp::Fneg),
    ("fnearest", UnaryOp::Fnearest),
    ("ffloor", UnaryOp::Ffloor),
    ("fceil", UnaryOp::Fceil),
    ("ftrunc", UnaryOp::Ftrunc),
    ("fpromote", UnaryOp::Fpromote),
    ("fdemote", UnaryOp::Fdemote),
    ("ptoi", UnaryOp::Ptoi),
    ("itop", UnaryOp::Itop),
];

pub const CONVERT: &[(&str, ConvertOp)] = &[
    ("sext", ConvertOp::Sext),
    ("uext", ConvertOp::Uext),
    ("itrunc", ConvertOp::Itrunc),
    ("stof", ConvertOp::Stof),
    ("utof", ConvertOp::Utof),
    ("ftos", ConvertOp::Ftos),
    ("ftou", ConvertOp::Ftou),
    ("bitcast", ConvertOp::Bitcast),
];

pub const ICMP: &[(&str, IntCC)] = &[
    ("icmp.eq", IntCC::Eq),
    ("icmp.ne", IntCC::Ne),
    ("icmp.slt", IntCC::Slt),
    ("icmp.sle", IntCC::Sle),
    ("icmp.sgt", IntCC::Sgt),
    ("icmp.sge", IntCC::Sge),
    ("icmp.ult", IntCC::Ult),
    ("icmp.ule", IntCC::Ule),
    ("icmp.ugt", IntCC::Ugt),
    ("icmp.uge", IntCC::Uge),
];

pub const FCMP: &[(&str, FloatCC)] = &[
    ("fcmp.eq", FloatCC::Eq),
    ("fcmp.ne", FloatCC::Ne),
    ("fcmp.lt", FloatCC::Lt),
    ("fcmp.le", FloatCC::Le),
    ("fcmp.gt", FloatCC::Gt),
    ("fcmp.ge", FloatCC::Ge),
];

pub fn lookup<T: Copy>(table: &[(&'static str, T)], name: &str) -> Option<T> {
    table.iter().find(|(n, _)| *n == name).map(|(_, v)| *v)
}

pub fn name_of<T: PartialEq>(table: &[(&'static str, T)], v: &T) -> &'static str {
    table.iter().find(|(_, x)| x == v).map(|(n, _)| *n).expect("every enum value is in the table")
}
