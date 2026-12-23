//! 复制、清零、比较一段内存。不引入 CRT，也不调用宿主。长度为零时不访问地址。
use super::*;
use cranelift_codegen::ir::{condcodes::IntCC, Block, MemFlags, Value};

/// 写死的长度不超过这么多时一句句展开，不写循环。
const SHORT: i64 = 128;

/// 程序自己的地址，不要求对齐。读出来没有用到时可以整条去掉。
pub(super) fn flags() -> MemFlags {
    MemFlags::new().with_notrap()
}

/// 把 `from..to` 切成一次能读写的小段，8 个字节的优先。
pub(super) fn pieces(from: i64, to: i64) -> impl Iterator<Item = (i64, ir::Type)> {
    let mut at = from;
    std::iter::from_fn(move || {
        let t = [I64, I32, I16, I8]
            .into_iter()
            .find(|t| at + i64::from(t.bytes()) <= to)?;
        at += i64::from(t.bytes());
        Some((at - i64::from(t.bytes()), t))
    })
}

/// 指令里的偏移只有 32 位，太远时先算出地址。
pub(super) fn near(b: &mut FunctionBuilder, p: Value, at: i64) -> (Value, i32) {
    match i32::try_from(at) {
        Ok(at) => (p, at),
        Err(_) => (b.ins().iadd_imm(p, at), 0),
    }
}

pub(super) fn load(b: &mut FunctionBuilder, t: ir::Type, p: Value, at: i64) -> Value {
    let (p, at) = near(b, p, at);
    b.ins().load(t, flags(), p, at)
}

pub(super) fn store(b: &mut FunctionBuilder, v: Value, p: Value, at: i64) {
    let (p, at) = near(b, p, at);
    b.ins().store(flags(), v, p, at);
}

/// 把 `p` 处的 `from..to` 写成 0。
pub(super) fn zero(b: &mut FunctionBuilder, p: Value, from: i64, to: i64) {
    if to - from > SHORT {
        let at = b.ins().iadd_imm(p, from);
        let n = b.ins().iconst(I64, to - from);
        let byte = b.ins().iconst(I8, 0);
        fill(b, at, byte, n);
        return;
    }
    for (at, t) in pieces(from, to) {
        let zero = b.ins().iconst(t, 0);
        store(b, zero, p, at);
    }
}

/// `n`：长度是写死的时候，它的值。
pub(super) fn copy(b: &mut FunctionBuilder, dst: Value, src: Value, len: Value, n: Option<i64>) {
    if let Some(n) = n.filter(|n| (0..=SHORT).contains(n)) {
        for (at, t) in pieces(0, n) {
            let v = load(b, t, src, at);
            store(b, v, dst, at);
        }
        return;
    }
    walk(b, dst, len, From::Memory(src));
}

/// 填 `len` 个字节 `byte`。
pub(super) fn fill(b: &mut FunctionBuilder, dst: Value, byte: Value, len: Value) {
    walk(b, dst, len, From::Byte(byte));
}

#[derive(Clone, Copy)]
enum From {
    Memory(Value),
    Byte(Value),
}

/// 往 `dst` 写 `n` 个字节。至少 8 个时一次写 8 个，最后不满 8 个的，用末尾的 8 个字节补上（和前面写过的重叠）。
fn walk(b: &mut FunctionBuilder, dst: Value, n: Value, from: From) {
    let [long, head, body, last, byte, one, done] = [(); 7].map(|()| b.create_block());
    let i = b.append_block_param(head, I64);
    let k = b.append_block_param(byte, I64);
    let zero = b.ins().iconst(I64, 0);
    let few = b.ins().icmp_imm(IntCC::UnsignedLessThan, n, 8);
    b.ins().brif(few, byte, &[zero.into()], long, &[]);

    b.switch_to_block(long);
    let end = b.ins().iadd_imm(n, -8);
    let word = match from {
        // 末尾的先读出来：往前挪的时候，前面写的可能盖掉它。
        From::Memory(src) => {
            let p = b.ins().iadd(src, end);
            load(b, I64, p, 0)
        }
        From::Byte(v) => {
            let v = b.ins().uextend(I64, v);
            b.ins().imul_imm(v, 0x0101_0101_0101_0101)
        }
    };
    b.ins().jump(head, &[zero.into()]);
    b.switch_to_block(head);
    let more = b.ins().icmp(IntCC::UnsignedLessThan, i, end);
    b.ins().brif(more, body, &[], last, &[]);
    b.switch_to_block(body);
    let v = match from {
        From::Memory(src) => {
            let p = b.ins().iadd(src, i);
            load(b, I64, p, 0)
        }
        From::Byte(_) => word,
    };
    let p = b.ins().iadd(dst, i);
    store(b, v, p, 0);
    let next = b.ins().iadd_imm(i, 8);
    b.ins().jump(head, &[next.into()]);
    b.switch_to_block(last);
    let p = b.ins().iadd(dst, end);
    store(b, word, p, 0);
    b.ins().jump(done, &[]);

    b.switch_to_block(byte);
    let more = b.ins().icmp(IntCC::UnsignedLessThan, k, n);
    b.ins().brif(more, one, &[], done, &[]);
    b.switch_to_block(one);
    let v = match from {
        From::Memory(src) => {
            let p = b.ins().iadd(src, k);
            load(b, I8, p, 0)
        }
        From::Byte(v) => v,
    };
    let p = b.ins().iadd(dst, k);
    store(b, v, p, 0);
    let next = b.ins().iadd_imm(k, 1);
    b.ins().jump(byte, &[next.into()]);
    b.switch_to_block(done);
}

/// 按无符号字节比较，结果是 -1、0、1。
pub(super) fn compare(b: &mut FunctionBuilder, x: Value, y: Value, n: Value) -> Value {
    let [long, head, body, last, byte, one, done] = [(); 7].map(|()| b.create_block());
    // 不一样的两段，低位的字节在前，所以比较以前先倒过来。
    let diff = b.create_block();
    let (l, r) = (
        b.append_block_param(diff, I64),
        b.append_block_param(diff, I64),
    );
    let i = b.append_block_param(head, I64);
    let k = b.append_block_param(byte, I64);
    let result = b.append_block_param(done, I32);
    let zero = b.ins().iconst(I64, 0);
    let equal = b.ins().iconst(I32, 0);
    let few = b.ins().icmp_imm(IntCC::UnsignedLessThan, n, 8);
    b.ins().brif(few, byte, &[zero.into()], long, &[]);

    b.switch_to_block(long);
    let end = b.ins().iadd_imm(n, -8);
    b.ins().jump(head, &[zero.into()]);
    b.switch_to_block(head);
    let more = b.ins().icmp(IntCC::UnsignedLessThan, i, end);
    b.ins().brif(more, body, &[], last, &[]);
    // 两边的一段不一样时去 `diff`，一样时去 `next`。
    let test = |b: &mut FunctionBuilder, t, at: Value, next: Block, arg: Value| {
        let p = b.ins().iadd(x, at);
        let q = b.ins().iadd(y, at);
        let (mut p, mut q) = (load(b, t, p, 0), load(b, t, q, 0));
        let ne = b.ins().icmp(IntCC::NotEqual, p, q);
        if t == I8 {
            // 只有一个字节，放到最前面，和倒过来以后的一样。
            (p, q) = (b.ins().uextend(I64, p), b.ins().uextend(I64, q));
        }
        b.ins()
            .brif(ne, diff, &[p.into(), q.into()], next, &[arg.into()]);
    };
    b.switch_to_block(body);
    let next = b.ins().iadd_imm(i, 8);
    test(b, I64, i, head, next);
    b.switch_to_block(last);
    test(b, I64, end, done, equal);

    b.switch_to_block(byte);
    let more = b.ins().icmp(IntCC::UnsignedLessThan, k, n);
    b.ins().brif(more, one, &[], done, &[equal.into()]);
    b.switch_to_block(one);
    let next = b.ins().iadd_imm(k, 1);
    test(b, I8, k, byte, next);

    b.switch_to_block(diff);
    let (l, r) = (b.ins().bswap(l), b.ins().bswap(r));
    let less = b.ins().icmp(IntCC::UnsignedLessThan, l, r);
    let neg = b.ins().iconst(I32, i64::from(u32::MAX));
    let pos = b.ins().iconst(I32, 1);
    let v = b.ins().select(less, neg, pos);
    b.ins().jump(done, &[v.into()]);
    b.switch_to_block(done);
    result
}
