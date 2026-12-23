/// 二叉树。类型不能直接包含自己，所以两边放在列表里。
record Tree {
    kids: List[Tree]
}

fn build(depth: I64) -> Tree {
    if depth == 0 {
        return Tree { kids: [] }
    }
    return Tree { kids: [build(depth - 1), build(depth - 1)] }
}

fn size(t: Tree) -> I64 {
    var n = 1
    for k in t.kids {
        set n = n + size(k)
    }
    return n
}

/// 很多小块内存：反复造出一棵树再丢掉。
strand Bench @1 {
    /// 返回所有树的节点数。
    /// n: 造几棵 13 层的树
    tool run(n: I64) -> String {
        var total = 0
        for i in 0..n {
            set total = total + size(build(12))
        }
        return "\{total}"
    }
}
