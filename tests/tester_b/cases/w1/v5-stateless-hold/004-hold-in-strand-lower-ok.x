// case: hold 写在线的 fn、tool、act、weave、during 及嵌套均合法且能降级
// stage: lower
// expect: ok
/// 接口。
interface Ping @1 {
    fn ping() -> I64
}

/// 带 hold 的线。
strand HoldDemo @1 {
    need p: Ping@1 optional
    var count: I64 = 0

    weave {
        hold {
            set count = count + 1
            hold {
                set count = count + 2
            }
        }
    }

    during p {
        hold {
            const v = p.ping()
            set count = count + v
        }
    }

    fn bump() {
        hold {
            set count = count + 1
        }
    }

    act add(n: I64) {
        forward {
            hold {
                set count = count + n
            }
        }
        backward {
            hold {
                set count = count - n
            }
        }
    }

    /// 读取并加一。
    tool inc() -> I64 {
        hold {
            bump()
        }
        return count
    }
}