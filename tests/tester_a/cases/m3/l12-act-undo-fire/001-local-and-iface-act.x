// case: 线内本地 act 与接口 act 的 do 调用
// stage: lower
// expect: ok
/// 外部接口。
interface Ledger @1 {
    act credit(amount: I64) -> I64 commutes
}

/// 记账线。
strand Booker @1 {
    need ledger: Ledger@1
    var local_sum: I64 = 0

    act add_local(n: I64) -> I64 {
        forward {
            set local_sum = local_sum + n
            return local_sum
        }
        backward(prev) {
            set local_sum = prev - n
        }
    }

    weave {
        const a = do add_local(n: 5)
        const b = do ledger.credit(amount: a)
        log("done=\{b}")
    }
}