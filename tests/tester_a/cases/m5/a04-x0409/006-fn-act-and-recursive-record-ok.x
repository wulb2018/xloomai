// case: Option[Unit] 用在 fn/act 不报 X0409；递归记录用在 tool 正常通过不卡死
// stage: types
// expect: ok
record Tree {
    val: I64
    children: List[Tree]
}

/// 线。
strand S @1 {
    fn helper(x: Option[Unit]) {
        log("\{x}")
    }

    act op(x: Option[Option[I64]]) {
        forward {
            log("\{x}")
        }
        backward {
        }
    }

    /// 递归记录工具。
    tool depth(t: Tree) -> I64 {
        return t.val + t.children.len()
    }
}