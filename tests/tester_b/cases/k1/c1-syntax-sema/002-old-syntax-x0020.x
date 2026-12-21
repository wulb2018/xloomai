// case: K1 C1 旧写法 migrate from T @N as old 报 X0020
// stage: syntax
// expect: error X0020 @ 13

/// 旧记录。
record S1 {
    n: I32
}

/// 旧写法测试线。
strand OldSyntax @2 {
    keep st: I64 = 0
    migrate from S1 @1 as old {
        return widen(old.n)
    }
}
