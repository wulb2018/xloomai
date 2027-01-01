/// 算式的树。类型不能直接包含自己，所以两边放在列表里。
choice Expr {
    num(value: I64)
    add(left: List[Expr], right: List[Expr])
}

fn depth(e: Expr) -> I64 {
    match e {
        num(v) => {
            return v
        }
        add(left, right) => {
            var n = 1
            for k in left {
                set n = n + depth(k)
            }
            for k in right {
                set n = n + depth(k)
            }
            return n
        }
    }
}

/// 循环里给树包一层。
strand Bench @1 {
    /// 返回树的层数。
    /// n: 包几层
    tool run(n: I64) -> String {
        var e = Expr.num(value: 1)
        for i in 0..n {
            set e = Expr.add(left: [e], right: [])
        }
        return "\{depth(e)}"
    }
}
