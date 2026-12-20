// case: M6 B3 依赖句柄当作值使用报 X0453
// stage: types
// expect: error X0453 @ 39
// expect: error X0453 @ 40
// expect: error X0453 @ 41
// expect: error X0453 @ 42
// expect: error X0453 @ 43
// expect: error X0453 @ 48
// expect: error X0453 @ 53

/// 膜。
membrane Eng @1 {
    from shared "Local\\b3_bad"
    field mode: U8 at 0 write
}

/// 接口。
interface Svc @1 {
    fn ping() -> I64
}

/// 包装记录。
record Holder[T] {
    item: T
}

/// 接收泛型参数的函数。
fn take[T](x: T) -> I64 {
    return 0
}

/// 依赖句柄不能当作值。
strand BadUses @1 {
    need eng: Eng@1
    need svc: Svc@1

    /// 测试各种把依赖句柄当作值的写法。
    tool bad() -> I64 {
        const h1 = eng
        var h2 = svc
        const r1 = take(eng)
        const xs = [eng]
        const rec: Holder[I64] = Holder { item: svc }
        return r1 + xs.len() + take(h1) + take(h2) + rec.item
    }

    fn ret_eng() -> I64 {
        return eng
    }

    fn match_svc(k: I64) -> I64 {
        return match k {
            _ => svc
        }
    }
}
